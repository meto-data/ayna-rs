use std::collections::BTreeMap;
use std::fs;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine;
use chrono::{Datelike, Local, TimeZone};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::clients::alerts::AlertManager;
use crate::clients::assignments::AssignmentManager;
use crate::clients::cafeteria::CafeteriaManager;
use crate::clients::calendar::today_calendar_events;
use crate::clients::courses::{Course, CourseManager};
use crate::clients::debis::{DebisClient, GradeDetail, ScheduleItem};
use crate::clients::deysis::DeysisBridge;
use crate::clients::exams::ExamScheduleManager;
use crate::clients::iibf::IibfNewsClient;
use crate::clients::lessons::LessonTracker;
use crate::clients::mail::OgrMailClient;
use crate::clients::messages::SakaiMessageManager;
use crate::clients::resources::ResourceWatcher;
use crate::clients::sakai::SakaiClient;
use crate::clients::weather::CommuteWeatherManager;
use crate::config::AppConfig;
use tracing::info;

/// Wire values stay compatible with the existing mirror and mobile panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AuthPhase {
    WaitingDebis,
    WaitingSakai,
    Completed,
}

impl AuthPhase {
    pub fn is_authenticated(self) -> bool {
        self == Self::Completed
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthStatus {
    pub status: AuthPhase,
    pub student_name: String,
    pub student_no: String,
    pub email: String,
    pub debis_logged_in: bool,
    pub sakai_logged_in: bool,
    pub error_msg: String,
    pub completed_at: Option<String>,
}

impl Default for AuthStatus {
    fn default() -> Self {
        Self {
            status: AuthPhase::WaitingDebis,
            student_name: String::new(),
            student_no: String::new(),
            email: String::new(),
            debis_logged_in: false,
            sakai_logged_in: false,
            error_msg: String::new(),
            completed_at: None,
        }
    }
}

pub struct AuthService {
    pub cfg: AppConfig,
    pub debis: Arc<DebisClient>,
    pub sakai: Arc<SakaiClient>,
    pub deysis: Arc<DeysisBridge>,
    pub cafeteria: CafeteriaManager,
    pub weather: CommuteWeatherManager,
    pub iibf: IibfNewsClient,
    pub exams: ExamScheduleManager,
    pub courses: Arc<CourseManager>,
    pub messages: Arc<SakaiMessageManager>,
    pub resources: Arc<ResourceWatcher>,
    pub mail: Arc<OgrMailClient>,
    pub lessons: Arc<LessonTracker>,
    state: RwLock<AuthStatus>,
    token: RwLock<String>,
    academic_cache: Mutex<Option<(Instant, Value)>>,
    session_check: Mutex<Option<(Instant, bool)>>,
    session_check_inflight: tokio::sync::Mutex<()>,
    // Tek-ucus (singleflight) + kisa TTL: ayna modulleri, on-isitma ve REST
    // ayni andan ayni agir kaynagi istediginde tek ag kazimasi yapilir.
    schedule_cache: Mutex<Option<(Instant, Value)>>,
    assignments_cache: Mutex<Option<(Instant, usize, Value)>>,
    schedule_inflight: tokio::sync::Mutex<()>,
    assignments_inflight: tokio::sync::Mutex<()>,
    exams_inflight: tokio::sync::Mutex<()>,
    academic_inflight: tokio::sync::Mutex<()>,
}

impl AuthService {
    pub fn new(cfg: AppConfig) -> Arc<Self> {
        let debis = Arc::new(DebisClient::new(&cfg));
        let sakai = Arc::new(SakaiClient::new(&cfg));
        let courses = Arc::new(CourseManager::new(
            sakai.clone(),
            cfg.data_path(".sakai_courses_cache.json"),
        ));
        let messages = Arc::new(SakaiMessageManager::new(sakai.clone()));
        let resources = Arc::new(ResourceWatcher::new(
            sakai.clone(),
            cfg.data_path(".sakai_material_state.json"),
        ));
        let lessons = Arc::new(LessonTracker::new(
            sakai.clone(),
            cfg.data_path(".sakai_lesson_cache.json"),
        ));
        let cafeteria = CafeteriaManager::new(debis.clone());
        let token = short_uuid();

        let svc = Self {
            deysis: Arc::new(DeysisBridge::new(&cfg)),
            weather: CommuteWeatherManager::new(),
            iibf: IibfNewsClient::new(),
            exams: ExamScheduleManager::new(cfg.data_path(".faculty_exams_cache.json")),
            debis,
            sakai,
            courses,
            messages,
            resources,
            mail: Arc::new(OgrMailClient::new()),
            lessons,
            cafeteria,
            cfg,
            state: RwLock::new(AuthStatus::default()),
            token: RwLock::new(token),
            academic_cache: Mutex::new(None),
            schedule_cache: Mutex::new(None),
            assignments_cache: Mutex::new(None),
            schedule_inflight: tokio::sync::Mutex::new(()),
            assignments_inflight: tokio::sync::Mutex::new(()),
            exams_inflight: tokio::sync::Mutex::new(()),
            academic_inflight: tokio::sync::Mutex::new(()),
            session_check: Mutex::new(None),
            session_check_inflight: tokio::sync::Mutex::new(()),
        };
        let arc = Arc::new(svc);
        arc.seed_state_from_sessions();
        arc
    }

    fn seed_state_from_sessions(&self) {
        let debis_exists = self.debis.session_file.exists();
        let sakai_exists = self.sakai.session_file.exists();
        if !debis_exists && !sakai_exists {
            return;
        }
        let info = self.debis.student_info();
        let user = self.sakai.user();
        let mut st = self.state.write().unwrap();
        st.status = AuthPhase::Completed;
        st.student_name = if !info.ad_soyad.is_empty() {
            info.ad_soyad.clone()
        } else {
            "METİN SELAYET".into()
        };
        st.student_no = if !info.ogrenci_no.is_empty() {
            info.ogrenci_no.clone()
        } else {
            "2024469135".into()
        };
        st.email = info.username.clone();
        st.debis_logged_in = info.logged_in || debis_exists;
        st.sakai_logged_in = user.logged_in || sakai_exists;
        st.completed_at = Some(Local::now().format("%H:%M:%S").to_string());
    }

    pub fn status(&self) -> AuthStatus {
        self.state.read().unwrap().clone()
    }

    pub fn is_authenticated(&self) -> bool {
        self.state.read().unwrap().status.is_authenticated()
    }

    pub fn token(&self) -> String {
        self.token.read().unwrap().clone()
    }

    pub fn generate_new_token(&self) -> String {
        let new = short_uuid();
        *self.token.write().unwrap() = new.clone();
        {
            let mut st = self.state.write().unwrap();
            st.status = AuthPhase::WaitingDebis;
            st.error_msg.clear();
            st.debis_logged_in = false;
            st.sakai_logged_in = false;
            st.student_name.clear();
            st.student_no.clear();
            st.email.clear();
            st.completed_at = None;
        }
        new
    }

    pub fn is_token_valid(&self, token: &str) -> bool {
        // Bekleme durumunda eşleştirme talepleri kabul edilir (telefondaki eski
        // sekmeler akışı tamamlayabilsin diye); COMPLETED'de ise yalnızca
        // güncel token geçerlidir — eski token'lar logout'ta ölür.
        {
            let st = self.state.read().unwrap();
            if matches!(st.status, AuthPhase::WaitingDebis | AuthPhase::WaitingSakai) {
                return true;
            }
        }
        !token.is_empty() && *self.token.read().unwrap() == token
    }

    /// ogrmail (Roundcube) gelen kutusu özeti: son postalar + okunmamış
    /// sayısı. Kimlik, otomatik yeniden-giriş dosyasından (chmod 600);
    /// posta gövdesi asla çekilmez — yalnız gönderen/konu/tarih.
    /// Postaları OKUNDU sayar ve güncel özeti döndürür (panel "okudum" akışı).
    pub async fn mail_mark_and_refresh(&self, uids: &[u64], limit: usize) -> Value {
        if !self.is_authenticated() {
            return json!({
                "success": false,
                "locked": true,
                "mails": [],
                "unread_count": 0,
            });
        }
        let password = self
            .sakai
            .read_creds()
            .map(|c| c.password)
            .unwrap_or_default();
        let st = self.status();
        let ok = self.mail.mark_read(uids).await;
        if !ok {
            return json!({
                "success": false,
                "reason": "Okundu işaretlenemedi; oturum yenilenecek.",
                "mails": [],
            });
        }
        self.mail
            .latest_mails_inner(limit, true, st.student_name.trim(), &st.student_no, &password)
            .await
    }

    pub async fn mail_summary(&self, limit: usize) -> Value {
        if !self.is_authenticated() {
            return json!({
                "success": false,
                "authenticated": false,
                "locked": true,
                "mails": [],
                "unread_count": 0,
            });
        }
        let st = self.status();
        let name = st.student_name.trim().to_string();
        let password = self
            .sakai
            .read_creds()
            .map(|c| c.password)
            .unwrap_or_default();
        self.mail
            .latest_mails(limit, &name, &st.student_no, &password)
            .await
    }

    /// Girişten hemen sonra tüm veri kaynaklarını arka planda ısıtır:
    /// ders programı, akademik veri, ödev/ileti havuzu, sınav takvimi,
    /// yemekhane, hava durumu ve İİBF duyuruları paralel çekilir.
    /// Ayna açıldığında ilk istekler TTL önbelleğine düşer; "yükleniyor"
    /// süresi dakikalar yerine saniyelere iner.
    pub async fn warm_caches(&self) {
        let started = std::time::Instant::now();
        let schedule = self.get_formatted_schedule();
        let academic = self.get_academic_data();
        let assignments = self.get_formatted_assignments(5);
        let exams = self.get_formatted_exams(false);
        let cafeteria = self.cafeteria.get_upcoming_menu();
        let weather = self.weather.analyze_status();
        let iibf = self.iibf.get_all_news(5, false);
        let (schedule, academic, assignments, exams, cafeteria, weather, iibf) =
            tokio::join!(schedule, academic, assignments, exams, cafeteria, weather, iibf);
        let empty = |v: &Value| v.as_object().map(|o| o.is_empty()).unwrap_or(false);
        info!(
            "On-isitma bitti ({} sn): ders programi={}, akademik={}, odev havuzu={}, sinavlar={}, yemekhane={}, hava={}, iibf={}",
            started.elapsed().as_secs(),
            if empty(&schedule) { "0" } else { "ok" },
            if empty(&academic) { "0" } else { "ok" },
            if empty(&assignments) { "0" } else { "ok" },
            if empty(&exams) { "0" } else { "ok" },
            if empty(&cafeteria) { "0" } else { "ok" },
            if empty(&weather) { "0" } else { "ok" },
            if iibf.is_empty() { "0" } else { "ok" },
        );
    }

    pub async fn check_existing_sessions(&self, force: bool) -> bool {
        // Await the actual result instead of returning an unverified auth flag.
        // Dropping/cancelling this future releases the guard automatically.
        let _guard = self.session_check_inflight.lock().await;
        self.check_existing_sessions_inner(force).await
    }

    async fn check_existing_sessions_inner(&self, force: bool) -> bool {
        {
            let last = self.session_check.lock().unwrap();
            if !force {
                if let Some((at, res)) = *last {
                    if at.elapsed() < Duration::from_secs(30) {
                        return res;
                    }
                }
            }
        }

        self.debis.load_session();
        self.sakai.load_session();
        let sakai_ok = self.sakai.is_valid().await;
        let debis_ok = self.debis.is_logged_in().await && !self.debis.is_server_down();
        let result = sakai_ok || debis_ok;

        if result {
            let info = self.debis.student_info();
            let mut st = self.state.write().unwrap();
            st.status = AuthPhase::Completed;
            st.debis_logged_in = debis_ok;
            st.sakai_logged_in = sakai_ok;
            st.student_name = if !info.ad_soyad.is_empty() {
                info.ad_soyad
            } else if !st.student_name.is_empty() {
                st.student_name.clone()
            } else {
                "METİN SELAYET".into()
            };
            st.student_no = if !info.ogrenci_no.is_empty() {
                info.ogrenci_no
            } else if !st.student_no.is_empty() {
                st.student_no.clone()
            } else {
                "2024469135".into()
            };
        }
        *self.session_check.lock().unwrap() = Some((Instant::now(), result));
        result
    }

    /// Canlı teyit başarısızsa (sunucu ayakta ama çerezler ölmüşse) COMPLETED
    /// durumunu düşürür; ayna QR moduna geçer. Sunucu erişilemezken çağrılmaz.
    /// Otomatik yeniden-giriş kimliğini yazar (.sakai_creds.json, chmod 600).
    /// Kullanıcı aynayı bir cihaz olarak kullanmayı seçtiği için giriş formu
    /// doldurulduğunda kayıt yapılır; dosya git dışıdır.
    fn save_sakai_creds(&self, eid: &str, password: &str) {
        let eid = eid.trim();
        if eid.is_empty() || password.is_empty() {
            return;
        }
        let path = self.cfg.data_path(".sakai_creds.json");
        let payload = serde_json::json!({ "eid": eid, "password": password });
        if let Ok(data) = serde_json::to_vec_pretty(&payload) {
            let tmp = path.with_extension("tmp.creds");
            if std::fs::write(&tmp, &data).is_ok() {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
                if std::fs::rename(&tmp, &path).is_ok() {
                    tracing::info!(
                        "[Sakai-Oturum] otomatik yenileme kimliği kaydedildi (chmod 600)"
                    );
                }
            }
        }
    }

    pub fn expire_sessions(&self) {
        if self.is_authenticated() {
            tracing::warn!("[Auth] canlı oturum teyidi başarısız; ayna WAITING_DEBIS'e düşüyor");
            self.generate_new_token();
        }
    }

    fn invalidate_data_caches(&self) {
        self.academic_cache.lock().unwrap().take();
        self.schedule_cache.lock().unwrap().take();
        self.assignments_cache.lock().unwrap().take();
        self.session_check.lock().unwrap().take();
    }

    pub async fn logout(&self) {
        self.deysis.mark_logged_out();
        self.debis.logout().await;
        self.sakai.logout().await;
        self.debis.jar.clear();
        self.sakai.jar.clear();
        clear_saved_credentials(&self.cfg);
        self.invalidate_data_caches();
        for name in [
            ".debis_session.json",
            "sakai_session.json",
            ".deysis_session.json",
            ".sakai_courses_cache.json",
            ".sakai_seen_notifications.json",
            // Otomatik yeniden-giriş kimliği de temizlenir: logout "gerçekten"
            // çıkış olsun; bir dahaki form girişi kimliği yeniden kaydeder.
            ".sakai_creds.json",
        ] {
            let _ = fs::remove_file(self.cfg.data_path(name));
        }
        {
            let mut st = self.state.write().unwrap();
            *st = AuthStatus::default();
        }
        self.generate_new_token();
    }

    fn saved_credentials(&self) -> SavedCredentials {
        load_saved_credentials(&self.cfg)
    }

    pub async fn handle_unified_login(
        &self,
        username: &str,
        password: &str,
        student_no: Option<&str>,
    ) -> (bool, String) {
        let u = username.trim();
        let p = password.trim();
        let raw_st = student_no.unwrap_or("").trim();
        if u.is_empty() || p.is_empty() {
            return (false, "Kullanıcı adı ve şifre boş bırakılamaz.".into());
        }
        let saved = self.saved_credentials();
        let info = self.debis.student_info();

        let st_no = if !raw_st.is_empty() {
            raw_st.split('@').next().unwrap_or("").trim().to_string()
        } else {
            let raw_u = u.split('@').next().unwrap_or("").trim();
            if raw_u.chars().all(|c| c.is_ascii_digit()) && raw_u.len() == 10 {
                raw_u.to_string()
            } else if saved.student_no.len() == 10
                && saved.student_no.chars().all(|c| c.is_ascii_digit())
            {
                saved.student_no.clone()
            } else if !info.ogrenci_no.is_empty() {
                info.ogrenci_no.clone()
            } else {
                String::new()
            }
        };
        if st_no.is_empty() {
            return (
                false,
                "Sakai doğrulaması için lütfen 10 haneli öğrenci numaranızı da girin.".into(),
            );
        }
        let sakai_eid = format!("{st_no}@ogr.deu.edu.tr");
        let email = if u.contains('@') {
            u.to_string()
        } else {
            format!("{st_no}@ogr.deu.edu.tr")
        };

        // Sakai ve DEBIS girisleri birbirinden bagimsiz: paralel acilirsa
        // login suresi ikisinin toplami degil, en yavasi kadar olur.
        // DEYSIS, DEBIS cerezlerine muhtac oldugundan ondan sonra calisir.
        let (sakai_ok, debis_ok) =
            tokio::join!(self.sakai.login(&sakai_eid, p), self.debis.login(u, p));
        if !sakai_ok {
            let err = self.sakai.last_error();
            if err.to_lowercase().contains("hatalı") {
                return (
                    false,
                    format!(
                        "Giriş başarısız! Kullanıcı adı veya şifreniz hatalı ({st_no}@ogr.deu.edu.tr)."
                    ),
                );
            }
            return (
                false,
                format!("Giriş başarısız! Sakai sunucu yanıtı: {err}"),
            );
        }
        {
            let mut st = self.state.write().unwrap();
            st.sakai_logged_in = true;
            st.student_no = st_no.clone();
            st.email = email.clone();
        }
        save_credentials(&self.cfg, &st_no, &email);

        let info = self.debis.student_info();
        let success_msg;
        if debis_ok {
            let name = if info.ad_soyad.is_empty() {
                "Dokuz Eylül Öğrencisi".to_string()
            } else {
                info.ad_soyad.clone()
            };
            let mut st = self.state.write().unwrap();
            st.debis_logged_in = true;
            st.student_name = name.clone();
            drop(st);
            success_msg = "DEBİS ve Sakai oturumu başarıyla açıldı!".to_string();
        } else {
            let cached = fs::read_to_string(&self.debis.session_file)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .and_then(|v| {
                    v.get("student_info")
                        .and_then(|s| s.get("ad_soyad"))
                        .and_then(Value::as_str)
                        .map(|s| s.to_string())
                });
            let name = if !info.ad_soyad.is_empty() {
                info.ad_soyad.clone()
            } else if let Some(c) = cached {
                c
            } else {
                let st = self.state.read().unwrap();
                if !st.student_name.is_empty() {
                    st.student_name.clone()
                } else {
                    "METİN SELAYET".into()
                }
            };
            {
                let mut st = self.state.write().unwrap();
                st.debis_logged_in = false;
                st.student_name = name.clone();
            }
            // DEBİS erişilemezken istemcinin logged_in flag'ini zorlamıyoruz:
            // önbellek/fallback akışları logged_in'e bakmadan çalışır; flag
            // yalancı bir "oturum var" söyleminden kurtulmuş olur.
            self.debis.update_student_fields(|i| {
                i.ad_soyad = name;
                i.ogrenci_no = st_no.clone();
                i.username = email.clone();
            });
            success_msg = "Sakai oturumu başarıyla açıldı! (DEBİS çevrim dışı, yerel ders programı ve önbellek devrede)".to_string();
        }

        let cookies = self.debis.jar.flat();
        let _ = self.deysis.login_with_keycloak(&cookies).await;

        {
            let mut st = self.state.write().unwrap();
            st.status = AuthPhase::Completed;
            st.completed_at = Some(Local::now().format("%H:%M:%S").to_string());
            st.error_msg.clear();
        }
        self.save_sakai_creds(&st_no, p);
        self.invalidate_data_caches();
        (true, success_msg)
    }

    pub async fn handle_sakai_login(
        &self,
        password: &str,
        student_no: Option<&str>,
    ) -> (bool, String) {
        let mut st_no = student_no.unwrap_or("").trim().to_string();
        if !st_no.is_empty() {
            st_no = st_no.split('@').next().unwrap_or("").trim().to_string();
        } else {
            st_no = self.state.read().unwrap().student_no.clone();
            if st_no.is_empty() {
                st_no = self.saved_credentials().student_no;
            }
        }
        if st_no.is_empty() {
            return (false, "Lütfen 10 haneli öğrenci numaranızı girin.".into());
        }
        {
            let mut st = self.state.write().unwrap();
            st.student_no = st_no.clone();
        }
        self.debis
            .update_student_fields(|i| i.ogrenci_no = st_no.clone());
        let email = {
            let st = self.state.read().unwrap();
            if st.email.is_empty() {
                format!("{st_no}@ogr.deu.edu.tr")
            } else {
                st.email.clone()
            }
        };
        save_credentials(&self.cfg, &st_no, &email);

        let eid = format!("{st_no}@ogr.deu.edu.tr");
        let ok = self.sakai.login(&eid, password.trim()).await;
        if !ok {
            let err =
                "Sakai girişi başarısız! Lütfen öğrenci numaranızı veya şifrenizi kontrol edin.";
            self.state.write().unwrap().error_msg = err.into();
            return (false, err.into());
        }
        {
            let mut st = self.state.write().unwrap();
            st.sakai_logged_in = true;
            st.status = AuthPhase::Completed;
            st.completed_at = Some(Local::now().format("%H:%M:%S").to_string());
            st.error_msg.clear();
        }
        self.invalidate_data_caches();
        (true, "Sakai eşleştirmesi tamamlandı!".into())
    }

    pub fn generate_qr_data_uri(url: &str) -> String {
        use qrcode::types::Color as ModuleColor;
        let Ok(code) = qrcode::QrCode::new(url.as_bytes()) else {
            return String::new();
        };
        // El yapımı SVG: qcrate'in svg renderer'ı sessiz bölgesiz + saydam
        // zeminli çiziyor; siyah ayna temasında bu "siyah üstüne siyah" QR
        // demek — telefonlar hiçbir zaman okuyamıyor. Kendi SVG'imizde
        // 4 modül beyaz sessiz bölge + beyaz plaka + siyah modüller var.
        let width = code.width();
        let quiet = 4;
        let total = width + quiet * 2;
        let colors = code.to_colors();
        let mut cmds = String::new();
        for y in 0..width {
            for x in 0..width {
                if matches!(colors[y * width + x], ModuleColor::Dark) {
                    cmds.push_str(&format!("M{x} {y}h1v1h-1z"));
                }
            }
        }
        let svg_string = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {total} {total}\"              width=\"{total}\" height=\"{total}\" shape-rendering=\"crispEdges\">\
             <rect width=\"{total}\" height=\"{total}\" fill=\"#ffffff\"/>\
             <path transform=\"translate({quiet},{quiet})\" d=\"{cmds}\" fill=\"#000000\"/></svg>"
        );
        format!(
            "data:image/svg+xml;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(svg_string)
        )
    }

    pub async fn get_formatted_schedule(&self) -> Value {
        // Kisa TTL (30 sn) + tek-ucus: paralel cagrilar DEBIS kazimasini
        // paylasir; ikinci gelen ilk bitene dek bekleyip onbellek okur.
        if let Some((at, v)) = self.schedule_cache.lock().unwrap().clone() {
            if at.elapsed() < Duration::from_secs(30) {
                return v;
            }
        }
        let _inflight = self.schedule_inflight.lock().await;
        if let Some((at, v)) = self.schedule_cache.lock().unwrap().clone() {
            if at.elapsed() < Duration::from_secs(30) {
                return v;
            }
        }
        let v = self.schedule_uncached().await;
        *self.schedule_cache.lock().unwrap() = Some((Instant::now(), v.clone()));
        v
    }

    async fn schedule_uncached(&self) -> Value {
        if !self.is_authenticated() {
            return json!({
                "success": false,
                "authenticated": false,
                "days": [],
                "today_courses": [],
                "status": "UNAUTHENTICATED",
            });
        }
        let items = self.debis.get_schedule().await;
        let info = self.debis.student_info();

        let grouped = group_schedule(&items);
        let day_order = ["Pazartesi", "Salı", "Çarşamba", "Perşembe", "Cuma"];
        let mut days = Vec::new();
        for d in day_order {
            let mut courses: Vec<Value> = grouped
                .iter()
                .filter(|g| g.gun == d)
                .map(|g| {
                    let (code, title) = split_course_name(&g.ders_adi);
                    json!({
                        "code": code,
                        "title": title,
                        "full_name": format!("{} {}", code, title).trim(),
                        "time_range": format!("{} - {}", g.start_time, g.end_time),
                        "start_time": g.start_time,
                        "end_time": g.end_time,
                        "location": clean_location(&g.raw_location, g.tip.as_deref().unwrap_or("")),
                        "instructor": clean_instructor(&g.instructor),
                        "tip": g.tip,
                        "devam_durumu": g.devam_durumu,
                    })
                })
                .collect();
            courses.sort_by(|a, b| {
                a.get("start_time")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .cmp(b.get("start_time").and_then(Value::as_str).unwrap_or(""))
            });
            days.push(json!({
                "day_name": d,
                "courses": courses,
                "course_count": courses.len(),
            }));
        }

        json!({
            "success": true,
            "authenticated": true,
            "student_name": if self.status().student_name.is_empty() { info.ad_soyad } else { self.status().student_name },
            "student_no": if self.status().student_no.is_empty() { info.ogrenci_no } else { self.status().student_no },
            "department": if info.bolum.is_empty() { "Yönetim Bilişim Sistemleri".to_string() } else { info.bolum },
            "days": days,
        })
    }

    pub async fn get_academic_data(&self) -> Value {
        if !self.is_authenticated() {
            return json!({
                "success": false,
                "authenticated": false,
                "student_name": "",
                "student_no": "",
                "program": "",
                "faculty": "",
                "gno": "--",
                "akts": "--",
                "kredi": "--",
                "current_courses": [],
                "completed_courses": [],
                "transcript": {"completed": [], "current": []},
            });
        }
        if let Some((at, cached)) = self.academic_cache.lock().unwrap().as_ref() {
            if at.elapsed() < Duration::from_secs(120) {
                return cached.clone();
            }
        }
        // Tek-ucus: transkript PDF cozumleme agirdir; paralel cagri
        // ikinci bir PDF indirimi baslatmaz.
        let _inflight = self.academic_inflight.lock().await;
        if let Some((at, cached)) = self.academic_cache.lock().unwrap().as_ref() {
            if at.elapsed() < Duration::from_secs(120) {
                return cached.clone();
            }
        }

        let info = self.debis.student_info();
        let st = self.status();
        let mut result = json!({
            "success": true,
            "authenticated": true,
            "student_name": if st.student_name.is_empty() { info.ad_soyad.clone() } else { st.student_name.clone() },
            "student_no": if st.student_no.is_empty() { info.ogrenci_no.clone() } else { st.student_no.clone() },
            "program": "Yönetim Bilişim Sistemleri (3. Sınıf)",
            "faculty": "İktisadi ve İdari Bilimler Fakültesi",
            "gno": 3.70,
            "gno_max": 4.00,
            "akts": 81,
            "akts_target": 240,
            "akts_percentage": 33.8,
            "kredi": 65,
            "current_courses": [],
            "completed_courses": [],
        });

        if let Some(ts) = self.debis.get_transcript_summary().await {
            if ts.gno > 0.0 {
                result["gno"] = json!((ts.gno * 100.0).round() / 100.0);
                result["akts"] = json!(ts.toplam_akts);
                result["kredi"] = json!(ts.toplam_kredi);
                result["akts_percentage"] =
                    json!(((ts.toplam_akts as f64 / 240.0) * 1000.0).round() / 10.0);
            }
        }

        let grades: Vec<GradeDetail> = self.debis.get_grades().await;
        let mut current = Vec::new();
        let mut current_src: Vec<&GradeDetail> = Vec::new();
        let mut completed = Vec::new();
        for g in &grades {
            let title = title_case(&g.ders_adi);
            if g.donem.contains("(Aktif)") && g.durum == "Alıyor" {
                current.push(json!({
                    "code": g.ders_kodu,
                    "title": title,
                    "arasinav": g.arasinav.clone().unwrap_or_else(|| "-".into()),
                    "final": g.final_.clone().unwrap_or_else(|| "-".into()),
                    "butunleme": g.butunleme.clone().unwrap_or_else(|| "-".into()),
                    "harf_notu": g.harf_notu.clone().unwrap_or_else(|| "-".into()),
                    "durum": g.durum,
                }));
                current_src.push(g);
            } else {
                completed.push(json!({
                    "code": g.ders_kodu,
                    "title": title,
                    "harf_notu": g.harf_notu.clone().unwrap_or_else(|| "-".into()),
                    "durum": g.durum,
                }));
            }
        }

        // Sınav notlarını aktif derslerle eşleştir: önce ders koduyla, tutmazsa
        // ders adının normalize edilmiş benzerliğiyle (>=0.90 tam, >=0.80 fuzzy).
        let exam_pool: Vec<&GradeDetail> = grades
            .iter()
            .filter(|g| {
                g.arasinav.is_some()
                    || g.yariyilici.is_some()
                    || g.final_.is_some()
                    || g.butunleme.is_some()
            })
            .collect();
        for (i, g) in current_src.iter().enumerate() {
            let mut best: Option<(&GradeDetail, f64, bool)> = None; // (grade, ratio, kod_eslesti)
            for p in &exam_pool {
                let (ratio, by_code) = if normalize_course_code(&p.ders_kodu)
                    == normalize_course_code(&g.ders_kodu)
                {
                    (1.0, true)
                } else {
                    (name_similarity(&p.ders_adi, &g.ders_adi), false)
                };
                let better = match &best {
                    None => true,
                    Some((_, br, bc)) => ratio > *br || (ratio == *br && by_code && !bc),
                };
                if better {
                    best = Some((p, ratio, by_code));
                }
            }
            let Some((p, ratio, by_code)) = best else { continue };
            if ratio < 0.80 {
                continue;
            }
            let match_kind = if by_code {
                "code"
            } else if ratio >= 0.90 {
                "exact"
            } else {
                "fuzzy"
            };
            // En son sınav: kronolojik sıra wholeleme > final > yariyil ici > arasinav
            let latest_kinds: [(&str, &Option<String>); 4] = [
                ("BÜTÜNLEME", &p.butunleme),
                ("FİNAL", &p.final_),
                ("YARIYIL İÇİ", &p.yariyilici),
                ("ARASINAV", &p.arasinav),
            ];
            let latest = latest_kinds.iter().find(|(_, s)| s.is_some());
            if let Some((kind, score)) = latest {
                current[i]["latest_exam"] = json!({
                    "kind": kind,
                    "score": score,
                    "ratio": (ratio * 100.0).round() / 100.0,
                    "match": match_kind,
                });
            }
            for (field, src) in [
                ("arasinav", &p.arasinav),
                ("final", &p.final_),
                ("butunleme", &p.butunleme),
            ] {
                if current[i][field] == "-" {
                    if let Some(s) = src {
                        current[i][field] = json!(s);
                    }
                }
            }
        }

        result["current_courses"] = json!(current);
        result["completed_courses"] = json!(completed);

        let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
        let empty_courses: Vec<Value> = Vec::new();
        let completed_for_dist = result["completed_courses"]
            .as_array()
            .unwrap_or(&empty_courses);
        for c in completed_for_dist {
            if let Some(g) = c.get("harf_notu").and_then(Value::as_str) {
                if g != "-" {
                    *counts.entry(g.trim().to_uppercase()).or_default() += 1;
                }
            }
        }
        let mut dist = Vec::new();
        for grade in ["AA", "BA", "BB", "CB", "CC", "DC", "DD", "FD", "FF", "B"] {
            if let Some(cnt) = counts.get(grade) {
                dist.push(json!({"grade": grade, "count": cnt, "label": format!("{cnt} Ders")}));
            }
        }
        result["grade_distribution"] = json!(dist);

        *self.academic_cache.lock().unwrap() = Some((Instant::now(), result.clone()));
        result
    }

    pub async fn get_formatted_exams(&self, force_refresh: bool) -> Value {
        // Tek-ucus kilidi: ayni anda gelen iki istem sirinav sayfasini iki
        // kez kazimaz. force gectiginde TTL yok; alt katman 4 saatlik disk
        // onbellegi tazelemekten sorumlu.
        let _inflight = self.exams_inflight.lock().await;
        self.exams_uncached(force_refresh).await
    }

    async fn exams_uncached(&self, force_refresh: bool) -> Value {
        if !self.is_authenticated() {
            return json!({"success": false, "authenticated": false, "available": false, "exams": []});
        }
        let courses: Vec<Course> = self.courses.get_enrolled_courses(false).await;
        let exams = self
            .exams
            .get_student_exams(&courses, "Yönetim Bilişim Sistemleri", force_refresh)
            .await;

        let mut upcoming = Vec::new();
        for ex in exams {
            let du = ex.get("days_until").and_then(Value::as_i64);
            if du.is_some_and(|d| d < 0) {
                continue;
            }
            let sections = ex
                .get("sections")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let first = sections.first();
            let branch = first
                .and_then(|s| s.get("branch"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let year = first
                .and_then(|s| s.get("year"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let rooms = ex
                .get("rooms")
                .and_then(Value::as_array)
                .map(|rs| {
                    rs.iter()
                        .map(|r| {
                            json!({
                                "name": r.get("name").cloned().unwrap_or(Value::String(String::new())),
                                "students": r.get("students").cloned().unwrap_or(json!(0)),
                                "staff": r.get("staff").cloned().unwrap_or(json!([])),
                                "has_main_teacher": r.get("has_main_teacher").and_then(Value::as_bool).unwrap_or(false),
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            upcoming.push(json!({
                "code": ex.get("code").cloned().unwrap_or(Value::String(String::new())),
                "name": ex.get("name").cloned().unwrap_or(Value::String(String::new())),
                "date": ex.get("date").cloned().unwrap_or(Value::String(String::new())),
                "formatted_date": ex.get("formatted_date").cloned().unwrap_or(Value::String(String::new())),
                "day_of_week": ex.get("day_of_week").cloned().unwrap_or(Value::String(String::new())),
                "days_until": ex.get("days_until").cloned().unwrap_or(Value::Null),
                "start": ex.get("start").cloned().unwrap_or(Value::String(String::new())),
                "end": ex.get("end").cloned().unwrap_or(Value::String(String::new())),
                "teachers": ex.get("teachers").cloned().unwrap_or(json!([])),
                "main_room": ex.get("main_room").cloned().unwrap_or(Value::String(String::new())),
                "rooms": rooms,
                "count": ex.get("count").cloned().unwrap_or(json!(0)),
                "branch": branch,
                "year": year,
            }));
        }

        let last_sync = self.exams.last_fetch_time();
        let meta = self.exams.meta();
        let term = format!(
            "{} {}",
            meta.get("academicYear")
                .and_then(Value::as_str)
                .unwrap_or(""),
            meta.get("term").and_then(Value::as_str).unwrap_or("")
        )
        .trim()
        .to_string();

        json!({
            "success": true,
            "authenticated": true,
            "available": !upcoming.is_empty(),
            "is_offline": self.exams.is_offline(),
            "last_sync": if last_sync.is_empty() { String::new() } else { last_sync.chars().take(16).collect() },
            "term": term,
            "exam_type": meta.get("examType").and_then(Value::as_str).unwrap_or(""),
            "semester_week": self.lessons.current_week(),
            "week_label": self
                .lessons
                .current_week()
                .map(|w| json!(format!("HAFTA {w}")))
                .unwrap_or(json!("")),
            "exams": upcoming,
        })
    }

    pub async fn get_formatted_assignments(&self, max_items: usize) -> Value {
        // Havuz taramasi (7 ders x ileti/duyuru) en agir kaynak: 20 sn TTL
        // + tek-ucus. Sakai/Mesajlar/Gano ayni havuza baglanir; tek tarama yeter.
        {
            let c = self.assignments_cache.lock().unwrap().clone();
            if let Some((at, n, v)) = c {
                if n == max_items && at.elapsed() < Duration::from_secs(20) {
                    return v;
                }
            }
        }
        let _inflight = self.assignments_inflight.lock().await;
        {
            let c = self.assignments_cache.lock().unwrap().clone();
            if let Some((at, n, v)) = c {
                if n == max_items && at.elapsed() < Duration::from_secs(20) {
                    return v;
                }
            }
        }
        let v = self.assignments_uncached(max_items).await;
        *self.assignments_cache.lock().unwrap() = Some((Instant::now(), max_items, v.clone()));
        v
    }

    async fn assignments_uncached(&self, max_items: usize) -> Value {
        if !self.is_authenticated() {
            return json!({
                "success": false,
                "authenticated": false,
                "assignments": [],
                "assignment_count": 0,
                "today_courses": [],
                "target_day_name": "Günün Dersleri",
                "messages": [],
                "calendar_events": [],
                "calendar_source": "",
                "notification_badge": {
                    "alert_level": "normal",
                    "pulse": false,
                    "alert_text": "Giriş Bekleniyor",
                    "has_assignment": false,
                    "has_message": false,
                    "has_cancellation": false,
                },
            });
        }

        let courses = self.courses.get_enrolled_courses(false).await;
        let site_refs: Vec<(String, String)> = courses
            .iter()
            .map(|c| (c.id.clone(), c.title.clone()))
            .collect();
        // Calendar discovery and material crawling are supplemental work.
        // Keep them off the first assignment/message response path.
        let lessons = self.lessons.clone();
        let resources = self.resources.clone();
        let scan_sites = site_refs.clone();
        tokio::spawn(async move {
            tokio::join!(
                lessons.refresh_if_stale(&scan_sites),
                resources.scan(&scan_sites),
            );
        });

        let mut course_map: BTreeMap<String, String> = BTreeMap::new();
        for c in &courses {
            let clean = Regex::new(r"\s*\d+\.Sube.*$")
                .unwrap()
                .replace_all(&c.title, "")
                .to_string();
            let clean = Regex::new(r"\(Yönetim.*?\)")
                .unwrap()
                .replace_all(&clean, "")
                .trim()
                .to_string();
            course_map.insert(c.id.clone(), clean);
        }

        let am = AssignmentManager::new(self.sakai.clone());
        let raw_asns = am.get_all_active_assignments().await.unwrap_or_default();
        let now_epoch = now_epoch();
        let mut upcoming = Vec::new();
        let mut past = Vec::new();
        let mut has_urgent = false;

        for a in raw_asns {
            let course_name = course_map
                .get(&a.site_id)
                .cloned()
                .unwrap_or_else(|| "Sakai LMS".into());
            let is_future = a.due_epoch >= now_epoch || a.due_epoch == 0;
            let (status_tr, badge_class) = if is_future {
                if a.is_submitted {
                    ("Teslim Edildi", "submitted")
                } else if a.status == "OPEN" {
                    if a.due_epoch > 0 {
                        let diff_hours = (a.due_epoch - now_epoch) as f64 / 3600.0;
                        if (0.0..=48.0).contains(&diff_hours) {
                            has_urgent = true;
                        }
                    }
                    ("Açık", "open")
                } else {
                    ("Kapalı", "closed")
                }
            } else if a.is_submitted {
                ("[Geçmiş] Teslim Edildi", "past-submitted")
            } else {
                ("[Geçmiş] Süresi Doldu", "past-expired")
            };

            let item = json!({
                "id": a.id,
                "title": a.title,
                "course_name": course_name,
                "due_date_text": format_date_tr(a.due_epoch),
                "is_submitted": a.is_submitted,
                "status": status_tr,
                "badge_class": badge_class,
                "due_epoch": a.due_epoch,
                "is_past": !is_future,
            });
            if is_future {
                upcoming.push(item);
            } else {
                past.push(item);
            }
        }

        upcoming.sort_by(|a, b| {
            let pa = if !a["is_submitted"].as_bool().unwrap_or(false)
                && a["status"].as_str() == Some("Açık")
            {
                0
            } else {
                1
            };
            let pb = if !b["is_submitted"].as_bool().unwrap_or(false)
                && b["status"].as_str() == Some("Açık")
            {
                0
            } else {
                1
            };
            pa.cmp(&pb).then_with(|| {
                let ea = a["due_epoch"].as_i64().unwrap_or(0);
                let eb = b["due_epoch"].as_i64().unwrap_or(0);
                let ea = if ea > 0 { ea } else { i64::MAX };
                let eb = if eb > 0 { eb } else { i64::MAX };
                ea.cmp(&eb)
            })
        });
        past.sort_by_key(|x| std::cmp::Reverse(x["due_epoch"].as_i64().unwrap_or(0)));

        let max_limit = max_items.min(4);
        let assignments = if upcoming.len() >= max_limit {
            upcoming.into_iter().take(max_limit).collect::<Vec<_>>()
        } else {
            let mut out = upcoming;
            let slots = 1.min(max_limit.saturating_sub(out.len()));
            if slots > 0 {
                out.extend(past.into_iter().take(slots));
            }
            out
        };

        // Today's courses + official DEYSİS attendance.
        let mut today_courses = Vec::new();
        let mut target_day_name = "Günün Dersleri".to_string();
        let sched = self.get_formatted_schedule().await;
        if let Some(days) = sched.get("days").and_then(Value::as_array) {
            let weekday = Local::now().weekday().num_days_from_monday() as usize;
            let day_names = ["Pazartesi", "Salı", "Çarşamba", "Perşembe", "Cuma"];
            target_day_name = if weekday < 5 {
                day_names[weekday].to_string()
            } else {
                "Pazartesi".to_string()
            };
            for d in days {
                if d.get("day_name").and_then(Value::as_str) != Some(&target_day_name) {
                    continue;
                }
                if let Some(courses) = d.get("courses").and_then(Value::as_array) {
                    for raw_c in courses.iter().take(5) {
                        let mut c = raw_c.clone();
                        let code = c.get("code").and_then(Value::as_str).unwrap_or("");
                        let title = c.get("title").and_then(Value::as_str).unwrap_or("");
                        let mut devam = c
                            .get("devam_durumu")
                            .and_then(Value::as_str)
                            .unwrap_or("ZORUNLU")
                            .to_string();
                        if title.to_uppercase().contains("YABANCI DİL")
                            && !title.to_uppercase().contains("MESLEKİ")
                        {
                            devam = "MUAF".into();
                        }
                        let is_exempt = devam == "MUAF";
                        let cookies = self.debis.jar.flat();
                        let att = self
                            .deysis
                            .get_course_attendance(
                                if code.is_empty() { title } else { code },
                                &cookies,
                            )
                            .await;
                        let (summary, remaining, offline, last_sync, badge) = if let Some(a) = att {
                            (
                                a.get("summary_text")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string(),
                                a.get("remaining_text")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string(),
                                a.get("is_offline")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false),
                                a.get("last_sync")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string(),
                                a.get("status_badge")
                                    .and_then(Value::as_str)
                                    .unwrap_or("CANLI")
                                    .to_string(),
                            )
                        } else if !self.deysis.is_logged_in() {
                            (
                                "DEYSİS Girişi Bekleniyor".into(),
                                "E-Yoklama Senkronize Edilecek".into(),
                                true,
                                String::new(),
                                "ÇEVRİM DIŞI".into(),
                            )
                        } else {
                            (
                                "Henüz Yoklama Girilmedi".into(),
                                "Kalan Hak: 4 Hafta".into(),
                                false,
                                String::new(),
                                "CANLI".into(),
                            )
                        };
                        c["devam_durumu"] = json!(devam);
                        c["is_exempt"] = json!(is_exempt);
                        c["attendance"] = json!({
                            "summary_text": summary,
                            "remaining_text": remaining,
                            "is_exempt": is_exempt,
                            "exemption_badge": if is_exempt { "MUAF" } else { "ZORUNLU" },
                            "is_offline": offline,
                            "status_badge": badge,
                            "last_sync": last_sync,
                        });
                        today_courses.push(c);
                    }
                    break;
                }
            }
        }

        // Ders iletileri + ders duyuruları tek havuzda; en yeni önce.
        tracing::info!("[Sakai-Msg] mesaj taramasi: {} kurs (paralel)", courses.len());
        let mut messages: Vec<Value> = Vec::new();
        let strip_html = Regex::new(r"<[^>]+>").unwrap();
        let courses_owned: Vec<Course> = courses.clone();

        // Her ders için ayrı asenkron görev; en fazla 4'ü aynı anda kazınır.
        // Sıralı taramada 7 ders x (ileti + duyuru) istekleri 10-25 sn
        // sürüyordu; paralelde 3-6 sn'ye iniyor.
        use futures_util::stream::{self, StreamExt};
        let mgr_all = self.messages.clone();
        let sakai_all = self.sakai.clone();
        let strip_re = strip_html.clone();
        let per_course = move |c: Course| {
            let mgr = mgr_all.clone();
            let sakai = sakai_all.clone();
            let strip_html = strip_re.clone();
            async move {
                let c_short = Regex::new(r"\s*\d+\.Sube.*$")
                    .unwrap()
                    .replace_all(&c.title, "")
                    .trim()
                    .to_string();
                let mut items: Vec<Value> = Vec::new();
                let msgs = mgr.get_course_messages(&c.id, &c.title).await;
                for m in msgs.iter().take(4) {
                    let sender_clean = m.sender.split('(').next().unwrap_or("").trim().to_string();
                    let sender_clean = if sender_clean.contains(',') {
                        let parts: Vec<&str> = sender_clean.split(',').collect();
                        format!("{} {}", title_case(parts.get(1).map(|s| s.trim()).unwrap_or("")), title_case(parts.first().map(|s| s.trim()).unwrap_or(""))).trim().to_string()
                    } else {
                        sender_clean
                    };
                    let msg_date = m.date.chars().take(10).collect::<String>();
                    let body_preview = {
                        let words: Vec<&str> = m.body.split_whitespace().collect();
                        if words.len() > 25 {
                            format!("{}...", words[..25].join(" "))
                        } else {
                            words.join(" ")
                        }
                    };
                    let is_cancel = AlertManager::is_cancellation(&format!("{} {}", m.subject, m.body));
                    items.push(json!({
                        "id": m.detail_id.clone().unwrap_or_else(short_uuid).chars().take(8).collect::<String>(),
                        "type": "MESAJ",
                        "subject": m.subject,
                        "body": body_preview,
                        "sender": sender_clean,
                        "course": c_short.clone(),
                        "date": msg_date,
                        "derstal_id": c.id.clone(),
                        "sender_raw": m.sender.clone(),
                        "ders_date": m.date.clone(),
                        "is_cancel_flag": is_cancel,
                        "tur": "MESAJ",
                    }));
                }
                // Ders duyurulari
                if let Some(ann) = sakai
                    .get_json(&format!("/direct/announcement/site/{}.json?count=4", c.id))
                    .await
                {
                    if let Some(anns) = ann.get("announcement_collection").and_then(Value::as_array) {
                        for a in anns.iter().take(4) {
                            let title = a.get("title").and_then(Value::as_str).unwrap_or("Ders Duyurusu").to_string();
                            let raw_date = a.get("createdOn").and_then(Value::as_str).or_else(|| a.get("goesLiveAt").and_then(Value::as_str)).unwrap_or("");
                            let ann_date = raw_date.chars().take(10).collect::<String>();
                            let creator = a.get("createdByDisplayName").and_then(Value::as_str).or_else(|| a.get("author").and_then(Value::as_str)).unwrap_or("Ders Duyurusu").to_string();
                            let body_txt = strip_html.replace_all(a.get("body").and_then(Value::as_str).unwrap_or(""), "").trim().to_string();
                            let body_preview = {
                                let words: Vec<&str> = body_txt.split_whitespace().collect();
                                if words.len() > 25 {
                                    format!("{}...", words[..25].join(" "))
                                } else {
                                    words.join(" ")
                                }
                            };
                            items.push(json!({
                                "id": short_uuid().chars().take(8).collect::<String>(),
                                "type": "DUYURU",
                                "subject": title,
                                "body": body_preview,
                                "sender": creator,
                                "course": c_short.clone(),
                                "date": ann_date,
                                "tur": "DUYURU",
                            }));
                        }
                    }
                }
                items
            }
        };

        let tasks = stream::iter(courses_owned.clone())
            .map(|c| per_course(c))
            .buffer_unordered(4);

        let mut per: Vec<Vec<Value>> = Vec::new();
        futures_util::pin_mut!(tasks);
        while let Some(items) = tasks.next().await {
            per.push(items);
        }

        // Siralama ozncesi okundu-bilgisi ve recent/cancel bayraklari tek
        // yerde hesaplanir (AlertManager durumu tum gorevlerden sonra).
        let alert_mgr = AlertManager::new(self.cfg.data_path(".notifications_state.json"));
        let now_date = Local::now().date_naive();
        let mut has_new_message = false;
        let mut has_cancellation = false;
        for item in per.into_iter().flatten() {
            let mut item = item;
            let tur = item.get("tur").and_then(Value::as_str).unwrap_or("MESAJ").to_string();
            if tur == "MESAJ" {
                let ders_id = item.get("derstal_id").and_then(Value::as_str).unwrap_or("").to_string();
                let ders_date = item.get("ders_date").and_then(Value::as_str).unwrap_or("").to_string();
                let subject = item.get("subject").and_then(Value::as_str).unwrap_or("").to_string();
                let sender = item.get("sender_raw").and_then(Value::as_str).unwrap_or("").to_string();
                let is_cancel = item.get("is_cancel_flag").and_then(Value::as_bool).unwrap_or(false);
                let hash_input = ders_date.chars().take(10).collect::<String>();
                let hash = AlertManager::hash_message(&ders_id, &sender, &hash_input, &subject);
                let is_read = alert_mgr.is_message_read(&hash);
                let msg_date = ders_date.chars().take(10).collect::<String>();
                let (recent24, within7) = if let Ok(dt) = chrono::NaiveDate::parse_from_str(&msg_date, "%Y-%m-%d") {
                    let diff = (now_date - dt).num_days();
                    (diff <= 1 && !is_read, diff <= 7)
                } else {
                    (false, false)
                };
                let active_cancel = is_cancel && recent24;
                if active_cancel {
                    has_cancellation = true;
                }
                if recent24 {
                    has_new_message = true;
                }
                item["is_recent"] = json!(recent24);
                item["is_within_7d"] = json!(within7);
                item["is_cancellation"] = json!(active_cancel);
            } else {
                let ann_date = item.get("date").and_then(Value::as_str).unwrap_or("").to_string();
                let within7 = chrono::NaiveDate::parse_from_str(&ann_date, "%Y-%m-%d").map(|dt| (now_date - dt).num_days() <= 7).unwrap_or(false);
                let recent24 = chrono::NaiveDate::parse_from_str(&ann_date, "%Y-%m-%d").map(|dt| (now_date - dt).num_days() <= 1).unwrap_or(false);
                item["is_recent"] = json!(recent24);
                item["is_within_7d"] = json!(within7);
                item["is_cancellation"] = json!(false);
            }
            item.as_object_mut().map(|o| {
                o.remove("tur");
                o.remove("derstal_id");
                o.remove("sender_raw");
                o.remove("ders_date");
                o.remove("is_cancel_flag");
            });
            messages.push(item);
        }

        // Kaynak Izleyici (10 dk tarama kelepçeli): yeni materyaller kalıcı
        // uyarı dosyasına yazilir; her havuz kuruluşunda gecerli kartlar okunur.
        {
            for card in self.resources.active_alerts() {
                messages.push(card);
            }
        }

        // Havuzu en yeni üste sırala; kalıcı önbelleğe yaz. Canlı sonuç boşsa
        // (ör. oturum henüz yenilenmemişse) önbellekteki son bilinen havuza dön.
        messages.sort_by(|a, b| {
            let d = |v: &Value| {
                v.get("date")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            };
            d(b).cmp(&d(a))
        });
        let pool_path = self.cfg.data_path(".sakai_messages_pool.json");
        if !messages.is_empty() {
            let top: Vec<Value> = messages.iter().take(40).cloned().collect();
            let _ = std::fs::write(
                &pool_path,
                serde_json::to_vec_pretty(&top).unwrap_or_default(),
            );
            tracing::info!("[Sakai-Msg] havuz: {} oge yazildi", top.len());
        } else if let Ok(cached_text) = std::fs::read_to_string(&pool_path) {
            if let Ok(pool) = serde_json::from_str::<Vec<Value>>(&cached_text) {
                tracing::warn!(
                    "[Sakai-Msg] canlı havuz bos; {} ogelik onbellek kullaniliyor",
                    pool.len()
                );
                messages = pool;
            }
        }

        // Gorunum kurali: son 7 gunde 4+ taze oge varsa en yeni 5'e kadar,
        // yoksa en yeni 3 gosterilir (eskiler de listelenir, bos ekran olmaz).
        let within7_count = messages
            .iter()
            .filter(|m| {
                m.get("is_within_7d")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            })
            .count();
        let limit = if within7_count >= 4 { 5 } else { 3 };
        messages.truncate(limit);
        tracing::info!(
            "[Sakai-Msg] gorunum: {} oge (7 gun icinde {} oge)",
            messages.len(),
            within7_count
        );

        let live = self.lessons.live_lesson();
        let upcoming = self.lessons.upcoming_lesson();
        let (alert_level, pulse, alert_text): (String, bool, String) =
            if let Some((course, _)) = live.clone() {
                (
                    "pulse".into(),
                    true,
                    format!(
                        "CANLI DERS: {}",
                        course.split('.').next().unwrap_or(&course)
                    ),
                )
            } else if let Some((course, _)) = upcoming.clone() {
                (
                    "pulse".into(),
                    false,
                    format!(
                        "Derse Az Kaldı: {}",
                        course.split('.').next().unwrap_or(&course)
                    ),
                )
            } else if has_cancellation {
                ("red".into(), true, "Acil Duyuru / Ders İptali!".into())
            } else if has_urgent && has_new_message {
                ("red".into(), true, "Yaklaşan Ödev & Yeni Mesaj".into())
            } else if has_urgent {
                ("red".into(), true, "Yaklaşan Ödev Teslimi".into())
            } else if has_new_message {
                ("yellow".into(), false, "Yeni Hoca Mesajı".into())
            } else {
                ("normal".into(), false, "Sistem Güncel".into())
            };

        let cal = today_calendar_events(true, &self.cfg.data_dir).await;
        let cal_events = cal.get("events").cloned().unwrap_or(json!([]));
        let cal_source = cal.get("source").cloned().unwrap_or(json!("Google Takvim"));

        let assignment_count = assignments.len();
        json!({
            "success": true,
            "authenticated": true,
            "assignments": assignments,
            "assignment_count": assignment_count,
            "live_lesson": if let Some((c, t)) = live { json!({"active": true, "course": c, "title": t}) } else { json!({"active": false}) },
            "upcoming_lesson": if let Some((c, t)) = upcoming { json!({"active": true, "course": c, "title": t}) } else { json!({"active": false}) },
            "semester_week": self.lessons.current_week(),
            "today_courses": today_courses,
            "target_day_name": target_day_name,
            "messages": messages.iter().take(5).collect::<Vec<_>>(),
            "calendar_events": cal_events,
            "calendar_source": cal_source,
            "notification_badge": {
                "alert_level": alert_level,
                "pulse": pulse,
                "alert_text": alert_text,
                "has_assignment": has_urgent,
                "has_message": !messages.is_empty(),
                "has_cancellation": has_cancellation,
            },
        })
    }
}

#[derive(Default)]
struct SavedCredentials {
    student_no: String,
    email: String,
}

fn load_saved_credentials(cfg: &AppConfig) -> SavedCredentials {
    let path = cfg.data_path(".sakai_user_config.json");
    let mut out = SavedCredentials::default();
    if let Ok(text) = fs::read_to_string(&path) {
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            out.student_no = v
                .get("student_no")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            out.email = v
                .get("email")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
        }
    }
    if out.student_no.is_empty() {
        if let Ok(text) = fs::read_to_string(cfg.data_path(".debis_session.json")) {
            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                if let Some(u) = v
                    .get("student_info")
                    .and_then(|s| s.get("username"))
                    .and_then(Value::as_str)
                {
                    let num = u.split('@').next().unwrap_or("").trim();
                    if num.len() == 10 && num.chars().all(|c| c.is_ascii_digit()) {
                        out.student_no = num.to_string();
                    }
                }
            }
        }
    }
    out
}

fn save_credentials(cfg: &AppConfig, student_no: &str, email: &str) {
    let path = cfg.data_path(".sakai_user_config.json");
    let mut v = fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .unwrap_or_else(|| json!({}));
    if !student_no.is_empty() {
        v["student_no"] = json!(student_no.trim());
    }
    if !email.is_empty() {
        v["email"] = json!(email.trim());
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(&v) {
        let _ = fs::write(path, bytes);
    }
}

fn clear_saved_credentials(cfg: &AppConfig) {
    let path = cfg.data_path(".sakai_user_config.json");
    let mut v = fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .unwrap_or_else(|| json!({}));
    if let Some(obj) = v.as_object_mut() {
        obj.remove("student_no");
        obj.remove("email");
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(&v) {
        let _ = fs::write(path, bytes);
    }
}

fn short_uuid() -> String {
    uuid::Uuid::new_v4().to_string().chars().take(8).collect()
}

fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn format_date_tr(epoch: i64) -> String {
    if epoch <= 0 {
        return "-".to_string();
    }
    let Some(dt) = Local.timestamp_opt(epoch, 0).single() else {
        return "-".to_string();
    };
    let now = Local::now();
    let diff = (dt.date_naive() - now.date_naive()).num_days();
    let time = dt.format("%H:%M").to_string();
    if diff == 0 {
        format!("Bugün {time}")
    } else if diff == 1 {
        format!("Yarın {time}")
    } else if (2..=6).contains(&diff) {
        let days = ["Pzt", "Sal", "Çar", "Per", "Cum", "Cmt", "Paz"];
        format!(
            "{} {time}",
            days[dt.weekday().num_days_from_monday() as usize]
        )
    } else {
        let months = [
            "Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara",
        ];
        format!("{} {} {time}", dt.day(), months[dt.month0() as usize])
    }
}

/// Ders kodunu karşılaştırma için normalize eder: "YBS 3023" -> "ybs3023"
fn normalize_course_code(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Ders adını karşılaştırma için normalize eder: küçük harf (Türkçe İ -> i),
/// alfabede olmayan karakterler elenir, boşluklar tekilleştirilir.
fn normalize_course_name(name: &str) -> String {
    // Türkçe karakterleri ASCII karşılığına katla: ı/i, ğ/g, ş/s ...
    let folded: String = name
        .chars()
        .map(|c| match c {
            'İ' | 'ı' => 'i',
            'ç' | 'Ç' => 'c',
            'ğ' | 'Ğ' => 'g',
            'ö' | 'Ö' => 'o',
            'ş' | 'Ş' => 's',
            'ü' | 'Ü' => 'u',
            'â' | 'Â' => 'a',
            'î' | 'Î' => 'i',
            'û' | 'Û' => 'u',
            other => other,
        })
        .collect::<String>()
        .to_lowercase();
    let filtered: String = folded
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect();
    filtered
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

/// 0.0..1.0 arası benzerlik: Levenshtein oranı ile kelime-kesişimi
/// (Jaccard) oranının maksimumu.
fn name_similarity(a: &str, b: &str) -> f64 {
    let na = normalize_course_name(a);
    let nb = normalize_course_name(b);
    if na.is_empty() || nb.is_empty() {
        return 0.0;
    }
    if na == nb {
        return 1.0;
    }
    let max_len = na.chars().count().max(nb.chars().count());
    let lev_ratio = (max_len - levenshtein(&na, &nb)) as f64 / max_len as f64;
    let ta: std::collections::HashSet<&str> = na.split_whitespace().collect();
    let tb: std::collections::HashSet<&str> = nb.split_whitespace().collect();
    let inter = ta.intersection(&tb).count();
    let union = ta.union(&tb).count();
    let jac = if union == 0 { 0.0 } else { inter as f64 / union as f64 };
    lev_ratio.max(jac)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn benzerlik_esikleri() {
        // Tam eşleşme
        assert!((name_similarity("Bilişimsel Sistemler Analizi", "Bilişimsel Sistemler Analizi") - 1.0).abs() < 1e-9);
        // Küçük harf / boşluk / İ farkı -> yüksek benzerlik (>=0.90)
        let r = name_similarity("İşletme Bilimi", "işletme bilimi");
        assert!(r >= 0.90, "r={r}");
        // Aksan farkı yok sayılır -> çok yüksek
        let r = name_similarity("Bilgisayar Donanımı", "Bilgisayar Donanimi");
        assert!(r >= 0.95, "r={r}");
        // Kısmi eşleşme (0.80..0.90 fuzzy bant)
        let r = name_similarity("Beden Eğitimi I", "Beden Eğitimi");
        assert!((0.80..0.90).contains(&r), "r={r}");
        // Alakasız -> düşük
        let r = name_similarity("Beden Eğitimi I", "Hukukun Temel Kavramları");
        assert!(r < 0.80, "r={r}");
        assert_eq!(normalize_course_code("YBS 3023"), "ybs3023");
    }
}

fn title_case(input: &str) -> String {
    input
        .split_whitespace()
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => {
                    let mut s = first.to_uppercase().collect::<String>();
                    s.push_str(&chars.as_str().to_lowercase());
                    s
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

struct GroupedCourse {
    gun: String,
    ders_adi: String,
    start_time: String,
    end_time: String,
    raw_location: String,
    instructor: String,
    tip: Option<String>,
    devam_durumu: String,
}

fn group_schedule(items: &[ScheduleItem]) -> Vec<GroupedCourse> {
    let mut grouped: Vec<GroupedCourse> = Vec::new();
    for item in items {
        if let Some(existing) = grouped
            .iter_mut()
            .find(|g| g.gun == item.gun && g.ders_adi == item.ders_adi)
        {
            if !item.saat_bitis.is_empty() {
                existing.end_time = item.saat_bitis.clone();
            }
        } else {
            grouped.push(GroupedCourse {
                gun: item.gun.clone(),
                ders_adi: item.ders_adi.clone(),
                start_time: item.saat_baslangic.clone(),
                end_time: item.saat_bitis.clone(),
                raw_location: item.derslik.clone(),
                instructor: item.ogretim_elemani.clone(),
                tip: item.tip.clone(),
                devam_durumu: item
                    .devam_durumu
                    .clone()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "ZORUNLU".into()),
            });
        }
    }
    // Keep deterministic insertion order by day/time, matching the source loop.
    grouped
}

fn clean_location(loc: &str, tip: &str) -> String {
    let loc = loc.trim();
    if loc.is_empty() || loc.to_uppercase().contains("DERSLIK DIŞI") {
        return if tip.to_uppercase().contains("UZAKTAN") {
            "Uzaktan Canlı Ders".into()
        } else {
            "Derslik Dışı".into()
        };
    }
    if let Ok(re) = Regex::new(r"(?i)^(.*?)-(?:Z|K\d+)(?:-\d+)?-(.+)$") {
        if let Some(c) = re.captures(loc) {
            let building = c[1].trim();
            let room = c[2].trim();
            let b_name = if building.contains("Konf") {
                "Konf. Salonu"
            } else if building.to_lowercase().contains("d blok") {
                "D Blok"
            } else if building.contains("Eski Amfi") {
                "Eski Amfi"
            } else if building.contains("Spor") {
                "Spor Salonu"
            } else {
                building
            };
            return format!("{room} • {b_name}");
        }
    }
    loc.to_string()
}

fn clean_instructor(inst: &str) -> String {
    let mut s = inst.trim().to_string();
    for (pat, rep) in [
        (r"(?i)\bPROF\.?\s*DR\.?\b\.?", "Prof. Dr."),
        (r"(?i)\bDR\.?\s*ÖĞR\.?\s*ÜYESİ\b\.?", "Dr. Öğr. Üyesi"),
        (r"(?i)\bDOÇ\.?\s*DR\.?\b\.?", "Doç. Dr."),
        (r"\.\.+", "."),
    ] {
        if let Ok(re) = Regex::new(pat) {
            s = re.replace_all(&s, rep).to_string();
        }
    }
    s
}

fn split_course_name(name: &str) -> (String, String) {
    let name = name.trim();
    if let Some((a, b)) = name.split_once('-') {
        return (a.trim().to_string(), b.trim().to_string());
    }
    if let Ok(re) = Regex::new(r"^([A-ZÇĞİÖŞÜ]{2,4}\s*\d{3,4})\s*(.*)$") {
        if let Some(c) = re.captures(name) {
            return (c[1].trim().to_string(), c[2].trim().to_string());
        }
    }
    (String::new(), name.to_string())
}

#[cfg(test)]
mod phase_tests {
    use super::*;

    #[test]
    fn auth_wire_contract_is_unchanged() {
        for (phase, wire) in [
            (AuthPhase::WaitingDebis, "WAITING_DEBIS"),
            (AuthPhase::WaitingSakai, "WAITING_SAKAI"),
            (AuthPhase::Completed, "COMPLETED"),
        ] {
            assert_eq!(serde_json::to_value(phase).unwrap(), json!(wire));
            assert_eq!(
                serde_json::from_value::<AuthPhase>(json!(wire)).unwrap(),
                phase
            );
            assert_eq!(phase.is_authenticated(), wire == "COMPLETED");
        }
        assert!(!AuthStatus::default().status.is_authenticated());
    }
}

#[cfg(test)]
mod transport_tests {
    use super::*;
    use axum::body::{to_bytes, Body};
    use axum::http::Request;
    use tower::ServiceExt;

    #[tokio::test]
    async fn slow_assignment_request_does_not_block_post_ack_or_sensor() {
        let dir = std::env::temp_dir().join(format!("ayna-transport-{}", short_uuid()));
        let cfg = AppConfig { data_dir: dir.clone(), ..AppConfig::from_env() };
        let app = crate::state::AppState::from_config(cfg);
        let io = crate::mirror::socketio::SocketIoState::new(app.clone());
        let router = crate::mirror::socketio::router(io);
        let response = router.clone().oneshot(Request::builder()
            .uri("/socket.io/?transport=polling&EIO=4").body(Body::empty()).unwrap()).await.unwrap();
        let bytes = to_bytes(response.into_body(), 10000).await.unwrap();
        let open: Value = serde_json::from_slice(&bytes[1..]).unwrap();
        let uri = format!("/socket.io/?transport=polling&EIO=4&sid={}", open["sid"].as_str().unwrap());
        let post = |body: &str| Request::builder().method("POST").uri(&uri)
            .body(Body::from(body.to_owned())).unwrap();
        router.clone().oneshot(post("40/MMM-DEU-Sakai,\u{1e}40/MMM-DEU-Sensor,")).await.unwrap();
        // Drain namespace acknowledgements before the actual request.
        router.clone().oneshot(Request::builder().uri(&uri).body(Body::empty()).unwrap()).await.unwrap();
        // Hold the real assignment singleflight lock to simulate an upstream stall.
        let blocked = app.auth.assignments_inflight.lock().await;
        let response = tokio::time::timeout(Duration::from_millis(500), router.clone().oneshot(post(
            "42/MMM-DEU-Sakai,[\"FETCH_SAKAI_ASSIGNMENTS\",{}]\u{1e}42/MMM-DEU-Sensor,[\"FETCH_SENSOR_DATA\",{}]"
        ))).await.expect("POST ack must not wait for assignments").unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        let response = tokio::time::timeout(Duration::from_millis(500), router.clone().oneshot(
            Request::builder().uri(&uri).body(Body::empty()).unwrap()
        )).await.expect("sensor must not wait for assignments").unwrap();
        let bytes = to_bytes(response.into_body(), 10000).await.unwrap();
        let payload = String::from_utf8_lossy(&bytes);
        assert!(payload.contains("SENSOR_DATA"));
        assert!(!payload.contains("SAKAI_ASSIGNMENTS_DATA"));
        drop(blocked);
        let response = tokio::time::timeout(Duration::from_millis(500), router.oneshot(
            Request::builder().uri(&uri).body(Body::empty()).unwrap()
        )).await.expect("assignments must complete after release").unwrap();
        let bytes = to_bytes(response.into_body(), 10000).await.unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("SAKAI_ASSIGNMENTS_DATA"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}

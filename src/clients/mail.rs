//! ogrmail (Roundcube) gelen kutusu özeti — ayna ve panel için son postalar.
//!
//! DEÜ öğrenci IMAP'ı dışa kapalı olduğundan akış Roundcube'un kendi web
//! arayüzünden yürür: `_task=login` (CSRF `_token` ile) → `_remote=1`
//! AJAX liste yanıtı. Yanıt makine-okunur JSON zarfıdır; `exec` gövdesinde
//! `add_message_row(uid, {satır}, {mesaj}, false)` çağrıları taşır.
//! Mahremiyet: yalnız gönderen + konu + tarih + boyut çekilir; gövde
//! asla indirilmez, aynada gösterilmez.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{json, Value};

use crate::clients::http::PersistentJar;

const BASE: &str = "https://ogrmail.deu.edu.tr";
const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";
/// 2 dakikalık liste önbelleği: ayna+panel aynı veriyi paylaşır, Roundcube
/// sayfası ihtiyaçtan sık ziyaret edilmez.
const TTL: Duration = Duration::from_secs(120);

pub struct OgrMailClient {
    http: reqwest::Client,
    jar: Arc<PersistentJar>,
    logged_in: AtomicBool,
    working_user: Mutex<Option<String>>,
    cache: Mutex<Option<(Instant, Value)>>,
    inflight: tokio::sync::Mutex<()>,
}

impl OgrMailClient {
    pub fn new() -> Self {
        // ogrmail'in TLS sertifikası geçersiz (kurum içi sertifika zinciri);
        // karşılıklı TLS yine de şifreli kalır, kimlik doğrulamadan feragat
        // göze alındı — okuma amaçlı tek istemci, DEÜ ağı.
        let jar = Arc::new(PersistentJar::new());
        let http = reqwest::Client::builder()
            .cookie_provider(jar.clone())
            .danger_accept_invalid_certs(true)
            .redirect(reqwest::redirect::Policy::limited(6))
            .timeout(Duration::from_secs(15))
            .user_agent(UA)
            .build()
            .expect("ogrmail HTTP client");
        Self {
            http,
            jar,
            logged_in: AtomicBool::new(false),
            working_user: Mutex::new(None),
            cache: Mutex::new(None),
            inflight: tokio::sync::Mutex::new(()),
        }
    }

    fn working_user_clone(&self) -> Option<String> {
        self.working_user.lock().unwrap().clone()
    }

    /// `METİN SELAYET` → `metin.selayet` (ASCII katlama, İ/I uyumu).
    fn fold_name(student_name: &str) -> String {
        student_name
            .chars()
            .map(|c| match c {
                'İ' => Some('i'),
                'I' => Some('i'),
                'Ş' => Some('s'),
                'ş' => Some('s'),
                'Ğ' => Some('g'),
                'ğ' => Some('g'),
                'Ç' => Some('c'),
                'ç' => Some('c'),
                'Ö' => Some('o'),
                'ö' => Some('o'),
                'Ü' => Some('u'),
                'ü' => Some('u'),
                _ => c.to_lowercase().next(),
            })
            .filter_map(|c| c)
            .filter(|c| c.is_ascii_alphanumeric())
            .collect()
    }

    /// Öğrenci adı + numarasından olası ogrmail kullanıcı adları.
    fn username_candidates(student_name: &str, student_no: &str) -> Vec<String> {
        let mut out = Vec::new();
        let parts: Vec<&str> = student_name.split_whitespace().collect();
        if parts.len() >= 2 {
            let first = Self::fold_name(parts[0]);
            let last = Self::fold_name(&parts[1..].join(""));
            if !first.is_empty() && !last.is_empty() {
                out.push(format!("{first}.{last}@ogr.deu.edu.tr"));
            }
        } else if parts.len() == 1 && !parts[0].is_empty() {
            let whole = Self::fold_name(parts[0]);
            if !whole.is_empty() {
                out.push(format!("{whole}@ogr.deu.edu.tr"));
            }
        }
        if !student_no.is_empty() {
            out.push(format!("{student_no}@ogr.deu.edu.tr"));
        }
        out
    }

    async fn fetch_text(&self, url: &str) -> Option<String> {
        let res = self.http.get(url).send().await.ok()?;
        if !res.status().is_success() {
            return None;
        }
        res.text().await.ok()
    }

    /// Roundcube'e giriş: CSRF token'ı alır, formu gönderir.
    async fn login(&self, user: &str, password: &str) -> bool {
        let Some(page) = self.fetch_text(&format!("{BASE}/?_task=login")).await else {
            tracing::warn!("[Ogrmail] giriş sayfası alınamadı");
            return false;
        };
        let token = Regex::new(r#"name="_token" value="([^"]+)""#)
            .ok()
            .and_then(|re| re.captures(&page).map(|c| c[1].to_string()));
        let Some(token) = token else {
            tracing::warn!("[Ogrmail] CSRF token bulunamadı");
            return false;
        };
        let params = [
            ("_token", token.as_str()),
            ("_task", "login"),
            ("_action", "login"),
            ("_user", user),
            ("_pass", password),
        ];
        // Yönlendirmesiz ama AYNI çerez kabını paylaşan istemci: 302 ->
        // `_task=mail` başarının işareti; oturum çerezi jar'a doğrudan yazılır.
        let no_redirect = reqwest::Client::builder()
            .cookie_provider(self.jar.clone())
            .danger_accept_invalid_certs(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(15))
            .user_agent(UA)
            .build()
            .ok();
        let Some(no_redirect) = no_redirect else {
            return false;
        };
        let res = no_redirect
            .post(format!("{BASE}/?_task=login"))
            .form(&params)
            .send()
            .await;
        match res {
            Ok(r) => {
                let loc = r
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                if loc.contains("_task=mail") {
                    *self.working_user.lock().unwrap() = Some(user.to_string());
                    self.logged_in.store(true, Ordering::Relaxed);
                    true
                } else {
                    let body = r.text().await.unwrap_or_default();
                    if body.contains("IMAP sunucusu") {
                        tracing::warn!("[Ogrmail] kurum IMAP servisi yanıtı vermiyor (geçici olabilir)");
                    } else {
                        tracing::warn!("[Ogrmail] giriş reddedildi (kullanıcı adı/şifre)");
                    }
                    false
                }
            }
            Err(_) => {
                tracing::warn!("[Ogrmail] giriş isteği başarısız");
                false
            }
        }
    }

    /// Son postalar (TTL önbellekli). `student_name` aynadaki ad-soyad,
    /// `student_no` DEBİS no, `password` SSO şifresi (creds dosyasından).
    pub async fn latest_mails(
        &self,
        limit: usize,
        student_name: &str,
        student_no: &str,
        password: &str,
    ) -> Value {
        self.latest_mails_inner(limit, false, student_name, student_no, password)
            .await
    }

    /// `force`: TTL'i yok sayar (okundu işaretlemesinden hemen sonra).
    pub async fn latest_mails_inner(
        &self,
        limit: usize,
        force: bool,
        student_name: &str,
        student_no: &str,
        password: &str,
    ) -> Value {
        if !force {
            if let Some((at, v)) = self.cache.lock().unwrap().clone() {
                if at.elapsed() < TTL {
                    return v;
                }
            }
        }
        let _guard = self.inflight.lock().await;
        if !force {
            if let Some((at, v)) = self.cache.lock().unwrap().clone() {
                if at.elapsed() < TTL {
                    return v;
                }
            }
        }

        if password.is_empty() {
            return json!({
                "success": false,
                "reason": "Kimlik bilgisi yok; QR ile giriş yapın.",
                "mails": [],
                "unread_count": 0,
            });
        }

        if !self.logged_in.load(Ordering::Relaxed) {
            let mut tried = false;
            let mut ok = false;
            if let Some(user) = self.working_user_clone() {
                ok = self.login(&user, password).await;
                tried = true;
            }
            if !ok {
                let candidates = Self::username_candidates(student_name, student_no);
                for cand in candidates {
                    if self.login(&cand, password).await {
                        ok = true;
                        tracing::info!("[Ogrmail] oturum açıldı: {cand}");
                        break;
                    }
                }
                tried = true;
            }
            if !ok {
                if !tried {
                    return json!({ "success": false, "reason": "Oturum kurulamadı.", "mails": [] });
                }
                return json!({
                    "success": false,
                    "reason": "ogrmail oturumu açılamadı (servis kapalı ya da kimlik reddi).",
                    "mails": [],
                    "unread_count": 0,
                });
            }
        }

        match self.fetch_list().await {
            Some(mut payload) => {
                if let Some(arr) = payload.get_mut("mails").and_then(Value::as_array_mut) {
                    arr.truncate(limit);
                }
                payload["limit"] = json!(limit);
                *self.cache.lock().unwrap() = Some((Instant::now(), payload.clone()));
                payload
            }
            None => {
                // Liste alınamadı (oturum düşmüş olabilir): bayrak düşür,
                // bir sonraki çağrıda yeniden giriş denensin.
                self.logged_in.store(false, Ordering::Relaxed);
                json!({
                    "success": false,
                    "reason": "Posta listesi alınamadı; oturum tazelenecek.",
                    "mails": [],
                    "unread_count": 0,
                })
            }
        }
    }

    /// INBOX listesini çeker ve ayrıştırır.
    async fn fetch_list(&self) -> Option<Value> {
        let res = self
            .http
            .get(format!(
                "{BASE}/?_task=mail&_action=list&_refresh=1&_mbox=INBOX&_remote=1"
            ))
            .header("X-Requested-With", "XMLHttpRequest")
            .header(reqwest::header::ACCEPT, "text/javascript")
            .send()
            .await
            .ok()?;
        if !res.status().is_success() {
            return None;
        }
        let body = res.text().await.ok()?;
        // Oturum koptuysa Roundcube giriş sayfası döner (JSON değil).
        let Ok(envelope) = serde_json::from_str::<Value>(&body) else {
            tracing::warn!("[Ogrmail] liste yanıtı JSON değil (oturum düşmüş olabilir)");
            return None;
        };
        let exec = envelope.get("exec").and_then(Value::as_str)?.to_string();
        let env = envelope.get("env").cloned().unwrap_or(json!({}));

        // Okunmamış sayısı: this.set_unread_count("INBOX",15,true,"");
        let unread = Regex::new(r#"set_unread_count\("INBOX",(\d+)"#)
            .ok()
            .and_then(|re| re.captures(&exec))
            .and_then(|c| c[1].parse::<i64>().ok())
            .unwrap_or(0);

        // add_message_row(uid,{...},{...},false) satırları: küme-parantez
        // eşleyiciyle iç JSON'ları çıkar (iç içe dize kaçışları güvenli).
        let rows = extract_message_rows(&exec);
        let address = self.working_user_clone().unwrap_or_default();
        let title_re = Regex::new(r#"title="([^"]+)"[^>]*>([^<]*)<"#).ok();
        let strip = Regex::new(r"<[^>]+>").ok();
        let mut mails = Vec::with_capacity(rows.len());
        for (uid, row, msg) in rows {
            let Ok(r) = serde_json::from_str::<Value>(&row) else {
                continue;
            };
            let subject = r.get("subject").and_then(Value::as_str).unwrap_or("");
            let fromto = r.get("fromto").and_then(Value::as_str).unwrap_or("");
            let date = r.get("date").and_then(Value::as_str).unwrap_or("");
            let size_kb = r.get("size").and_then(Value::as_str).unwrap_or("");
            let (from_name, from_email) = match &title_re {
                Some(re) => match re.captures(fromto) {
                    Some(c) => (
                        c[2].trim().to_string(),
                        c[1].trim().to_string(),
                    ),
                    None => {
                        let t = strip
                            .as_ref()
                            .map(|s| s.replace_all(fromto, "").trim().to_string())
                            .unwrap_or_default();
                        (t, String::new())
                    }
                },
                None => (String::new(), String::new()),
            };
            let unread_row = msg.contains("\"recent\":1");
            mails.push(json!({
                "uid": uid,
                "subject": subject,
                "from_name": from_name,
                "from_email": from_email,
                "date": date,
                "size": size_kb,
                "is_new": unread_row,
            }));
        }
        let total = env
            .get("messagecount")
            .and_then(Value::as_i64)
            .unwrap_or(mails.len() as i64);
        Some(json!({
            "success": true,
            "address": address,
            "unread_count": unread,
            "total_inbox": total,
            "mails": mails,
        }))
    }

    /// Postaları OKUNDU sayar (Roundcube `mark` aksiyonu; CSRF request_token
    /// gövdede taşınır). `uids` boşsa kutudaki tüm iletiler okundu sayılır.
    /// Başarıda liste önbelleği düşürülür; bir sonraki özet taze gelir.
    pub async fn mark_read(&self, uids: &[u64]) -> bool {
        // Oturum yoksa önce gir.
        if !self.logged_in.load(Ordering::Relaxed) {
            tracing::warn!("[Ogrmail] okundu işaretleme için oturum yok; önce özet çağrılmalı");
            return false;
        }
        // request_token: /?_task=mail sayfasından ayrıştırılır.
        let Ok(resp) = self.http.get(format!("{BASE}/?_task=mail")).send().await else {
            return false;
        };
        let Ok(body) = resp.text().await else {
            return false;
        };
        let flat: String = body.chars().filter(|c| *c != '\n').collect();
        let token = Regex::new(r#"request_token":"([^"]+)""#)
            .ok()
            .and_then(|re| re.captures(&flat))
            .map(|c| c[1].to_string());
        let Some(token) = token else {
            // Sayfa JSON değilse oturum düşmüş olabilir.
            self.logged_in.store(false, Ordering::Relaxed);
            return false;
        };
        // uid listesi: boşsa tüm kutu (ilk sayfa) — değilsse verilen küme.
        let uid_param = if uids.is_empty() {
            "all".to_string()
        } else {
            uids.iter()
                .map(|u| u.to_string())
                .collect::<Vec<_>>()
                .join(",")
        };
        if uid_param == "all" {
            // Tüm kutu: listeyi çek, uyduğumuz uid'leri topla.
            match self.fetch_all_uids().await {
                Some(list) if !list.is_empty() => {
                    let csv = list.join(",");
                    return self.mark_read_post(&token, &csv).await;
                }
                _ => return false,
            }
        }
        self.mark_read_post(&token, &uid_param).await
    }

    async fn mark_read_post(&self, token: &str, uid_csv: &str) -> bool {
        let res = self
            .http
            .post(format!("{BASE}/?_task=mail&_action=mark&_remote=1"))
            .header("X-Requested-With", "XMLHttpRequest")
            .form(&[
                ("_token", token),
                ("_mbox", "INBOX"),
                ("_uid", uid_csv),
                ("_flag", "read"),
            ])
            .send()
            .await;
        match res {
            Ok(r) if r.status().is_success() => {
                self.cache.lock().unwrap().take();
                tracing::info!("[Ogrmail] {uid_csv} → okundu işaretlendi");
                true
            }
            _ => {
                tracing::warn!("[Ogrmail] okundu işaretleme başarısız");
                false
            }
        }
    }

    /// INBOX ilk sayfanın tüm ileti uid'leri.
    async fn fetch_all_uids(&self) -> Option<Vec<String>> {
        let body = self
            .http
            .get(format!(
                "{BASE}/?_task=mail&_action=list&_refresh=1&_mbox=INBOX&_remote=1"
            ))
            .header("X-Requested-With", "XMLHttpRequest")
            .send()
            .await
            .ok()?
            .text()
            .await
            .ok()?;
        let exec = serde_json::from_str::<Value>(&body).ok()?.get("exec")?.to_string();
        let re = Regex::new(r"add_message_row\((\d+),").ok()?;
        Some(
            re.captures_iter(&exec)
                .filter_map(|c| c[1].parse::<u64>().ok().map(|_| c[1].to_string()))
                .collect(),
        )
    }
}

/// `add_message_row(uid,{satır},{mesaj},…)` çağrılarını ayıklar.
fn extract_message_rows(exec: &str) -> Vec<(u64, String, String)> {
    let mut out = Vec::new();
    let bytes = exec.as_bytes();
    let mut i = 0usize;
    while let Some(rel) = exec[i..].find("add_message_row(") {
        let start = i + rel + "add_message_row(".len();
        // uid
        let after = exec[start..].trim_start();
        let Some(uid_end) = after.find(',') else {
            break;
        };
        let uid = match after[..uid_end].trim().parse::<u64>() {
            Ok(u) => u,
            Err(_) => {
                i = start;
                continue;
            }
        };
        // 2 JSON bloğu (satır + mesaj)
        let (row, next) = match read_brace_block(bytes, start) {
            Some(x) => x,
            None => break,
        };
        let (msg, next2) = match read_brace_block(bytes, next) {
            Some(x) => x,
            None => (String::new(), next),
        };
        out.push((uid, row, msg));
        i = next2;
    }
    out
}

/// Sıradaki `{...}` bloğunu dize kaçışlarına dikkat ederek okur;
/// (blok, sonraki konum) döner.
fn read_brace_block(bytes: &[u8], from: usize) -> Option<(String, usize)> {
    let start = (from..bytes.len()).find(|&p| bytes[p] == b'{')?;
    let mut depth = 0i32;
    let mut in_string = false;
    let mut esc = false;
    let mut p = start;
    while p < bytes.len() {
        let c = bytes[p];
        if esc {
            esc = false;
            p += 1;
            continue;
        }
        match c {
            b'\\' if in_string => {
                esc = true;
            }
            b'"' => in_string = !in_string,
            b'{' if !in_string => depth += 1,
            b'}' if !in_string => {
                depth -= 1;
                if depth == 0 {
                    return Some((
                        std::str::from_utf8(&bytes[start..=p]).unwrap_or_default().to_string(),
                        p + 1,
                    ));
                }
            }
            _ => {}
        }
        p += 1;
    }
    None
}

// r_apds9960 — APDS-9960 jest sensörünün Rust okuyucusu.
//
// sensors/apds9960.py ile birebir aynı davranır: aynı uç noktalara POST
// atar, aynı log satırlarını basar, aynı jest eşlemesini kullanır.
// El hareketi yönüne göre ayna sayfaları arasında geçiş yapılır.
//
// Donanım: APDS-9960, I²C veriyolu 1 üzerinde 0x39 adresinde. Sensör dört
// kızılötesi fotodiyot (yukarı/aşağı/sol/sağ) ile el hareketinin yönünü
// ölçer. Jest motoru ham U/D/L/R değerlerini kendi FIFO'sunda biriktirir;
// yön kararı bizim tarafımızda, aşağıdaki iki adımda verilir:
//   1. process_gesture_data: FIFO verisinden ilk/son ölçüm çiftlerini
//      oranlayıp U-D ve L-R deltasını hesaplar (yaklaşma/uzaklaşma dahil).
//   2. decode_gesture: delta ve sayaçlara göre yönü seçer.
//
// Kayıt adresleri ve eşikler Python tarafındaki apds9960 paketiyle birebir
// tutarlı tutuldu ki iki okuyucu aynı ham veriden aynı sonucu çıkarsın.

use rppal::i2c::I2c;
use serde_json::json;
use std::error::Error;
use std::thread::sleep;
use std::time::{Duration, Instant};

const REMOTE_ACTION_URL: &str = "http://127.0.0.1:5050/api/mirror/remote-action";
const DEV_LOG_URL: &str = "http://127.0.0.1:5050/api/dev/sensor-log";
const I2C_ADDR: u16 = 0x39;
const DEBOUNCE_SEC: f64 = 0.5;
const HEARTBEAT_SEC: f64 = 5.0;
const TIME_FIFO_PAUSE: Duration = Duration::from_millis(30);

// Kayıt adresleri (Python paketindeki harita).
const REG_ENABLE: u8 = 0x80;
const REG_ATIME: u8 = 0x81;
const REG_WTIME: u8 = 0x83;
const REG_AILTL: u8 = 0x84;
const REG_AILTH: u8 = 0x85;
const REG_AIHTL: u8 = 0x86;
const REG_AIHTH: u8 = 0x87;
const REG_PILT: u8 = 0x89;
const REG_PIHT: u8 = 0x8b;
const REG_PERS: u8 = 0x8c;
const REG_CONFIG1: u8 = 0x8d;
const REG_PPULSE: u8 = 0x8e;
const REG_CONTROL: u8 = 0x8f;
const REG_CONFIG2: u8 = 0x90;
const REG_ID: u8 = 0x92;
const REG_POFFSET_UR: u8 = 0x9d;
const REG_POFFSET_DL: u8 = 0x9e;
const REG_CONFIG3: u8 = 0x9f;
const REG_GPENTH: u8 = 0xa0;
const REG_GEXTH: u8 = 0xa1;
const REG_GCONF1: u8 = 0xa2;
const REG_GCONF2: u8 = 0xa3;
const REG_GOFFSET_U: u8 = 0xa4;
const REG_GOFFSET_D: u8 = 0xa5;
const REG_GOFFSET_L: u8 = 0xa7;
const REG_GOFFSET_R: u8 = 0xa9;
const REG_GCONF3: u8 = 0xAA;
const REG_GCONF4: u8 = 0xaB;
const REG_GFLVL: u8 = 0xae;
const REG_GSTATUS: u8 = 0xaf;
const REG_GFIFO_U: u8 = 0xfc;

// Jest çözme eşikleri (Python paketiyle aynı).
const GESTURE_THRESHOLD_OUT: u8 = 10;
const GESTURE_SENSITIVITY_1: f64 = 50.0;
const GESTURE_SENSITIVITY_2: f64 = 20.0;

// Geçerli cihaz kimlikleri.
const VALID_IDS: [u8; 3] = [0xab, 0x9c, 0xa8];

// Jest yön kodları (Python paketiyle aynı numaralar).
const DIR_NONE: u8 = 0;
const DIR_LEFT: u8 = 1;
const DIR_RIGHT: u8 = 2;
const DIR_UP: u8 = 3;
const DIR_DOWN: u8 = 4;
const DIR_NEAR: u8 = 5;
const DIR_FAR: u8 = 6;

const STATE_NEAR: u8 = 1;
const STATE_FAR: u8 = 2;

fn push_dev_log(level: &str, message: &str, state: serde_json::Value) {
    let _ = ureq::post(DEV_LOG_URL)
        .timeout(Duration::from_millis(800))
        .send_json(json!({
            "sensor": "apds9960",
            "level": level,
            "message": message,
            "state": state,
        }));
}

fn send_action(action: &str) {
    if let Err(err) = ureq::post(REMOTE_ACTION_URL)
        .timeout(Duration::from_secs(2))
        .send_json(json!({ "action": action }))
    {
        println!("[APDS] Köprü hatası: {}", err);
    }
}

// Jest çözücünün iç durumu. Python paketindeki GestureData + sayaçların
// Rust karşılığı; hepsi her jest arasında sıfırlanır.
#[derive(Default)]
struct GestureData {
    u_data: [u8; 32],
    d_data: [u8; 32],
    l_data: [u8; 32],
    r_data: [u8; 32],
    index: usize,
    total_gestures: usize,
}

struct Apds9960 {
    i2c: I2c,
    gdata: GestureData,
    ud_delta: f64,
    lr_delta: f64,
    ud_count: i32,
    lr_count: i32,
    near_count: u32,
    far_count: u32,
    gesture_state: u8,
    gesture_motion: u8,
}

impl Apds9960 {
    fn rb(&mut self, reg: u8) -> Result<u8, Box<dyn Error>> {
        Ok(self.i2c.smbus_read_byte(reg)?)
    }
    fn wb(&mut self, reg: u8, val: u8) -> Result<(), Box<dyn Error>> {
        self.i2c.smbus_write_byte(reg, val)?;
        Ok(())
    }
    // setMode: ENABLE kaydındaki ilgili biti açar/kapar. mode parametresi
    // bit numarasıdır (0=güç, 2=yakınlık, 3=bekleme, 6=jest). 7 = hepsi.
    fn set_mode(&mut self, mode: u8, enable: bool) -> Result<(), Box<dyn Error>> {
        let mut val = self.rb(REG_ENABLE)?;
        if mode == 7 {
            val = if enable { 0x7f } else { 0x00 };
        } else if enable {
            val |= 1 << mode;
        } else {
            val &= !(1 << mode);
        }
        self.wb(REG_ENABLE, val)
    }

    // Kurulum: Python paketinin __init__ sırası. Cihaz kimliğini doğrular,
    // tüm özellikleri kapatır, ışık/yakınlık/jest kayıtlarına varsayılan
    // değerleri yazar. Jest motoru henüz çalışmıyor; onu
    // enable_gesture_sensor açar.
    fn new() -> Result<Self, Box<dyn Error>> {
        let mut i2c = I2c::new()?;
        i2c.set_slave_address(I2C_ADDR)?;
        let mut s = Apds9960 {
            i2c,
            gdata: GestureData::default(),
            ud_delta: 0.0,
            lr_delta: 0.0,
            ud_count: 0,
            lr_count: 0,
            near_count: 0,
            far_count: 0,
            gesture_state: 0,
            gesture_motion: DIR_NONE,
        };
        let id = s.rb(REG_ID)?;
        if !VALID_IDS.contains(&id) {
            return Err(format!("geçersiz cihaz kimliği: {:#x}", id).into());
        }
        s.set_mode(7, false)?;
        s.wb(REG_ATIME, 219)?;
        s.wb(REG_WTIME, 246)?;
        s.wb(REG_PPULSE, 0x87)?;
        s.wb(REG_POFFSET_UR, 0)?;
        s.wb(REG_POFFSET_DL, 0)?;
        s.wb(REG_CONFIG1, 0x60)?;
        s.set_led_drive(0)?;
        s.set_proximity_gain(2)?;
        s.set_ambient_gain(1)?;
        s.wb(REG_PILT, 0)?;
        s.wb(REG_PIHT, 50)?;
        s.wb(REG_AILTL, 0xff)?;
        s.wb(REG_AILTH, 0xff)?;
        s.wb(REG_AIHTL, 0)?;
        s.wb(REG_AIHTH, 0)?;
        s.wb(REG_PERS, 0x11)?;
        s.wb(REG_CONFIG2, 0x01)?;
        s.wb(REG_CONFIG3, 0)?;
        s.wb(REG_GPENTH, 40)?;
        s.wb(REG_GEXTH, 30)?;
        s.wb(REG_GCONF1, 0x40)?;
        s.set_gesture_gain(2)?;
        s.set_gesture_led_drive(0)?;
        s.set_gesture_wait_time(1)?;
        s.wb(REG_GOFFSET_U, 0)?;
        s.wb(REG_GOFFSET_D, 0)?;
        s.wb(REG_GOFFSET_L, 0)?;
        s.wb(REG_GOFFSET_R, 0)?;
        s.wb(0xa6, 0xc9)?; // GPULSE (paketin kayıt haritasındaki adres)
        s.wb(REG_GCONF3, 0)?;
        s.set_gesture_int_enable(false)?;
        Ok(s)
    }

    // CONTROL (0x8F) kaydının bit alanları: LED akımı [7:6],
    // yakınlık kazancı [3:2], ışık kazancı [1:0].
    fn set_led_drive(&mut self, drive: u8) -> Result<(), Box<dyn Error>> {
        let mut val = self.rb(REG_CONTROL)?;
        val &= 0b00111111;
        val |= (drive & 0b11) << 6;
        self.wb(REG_CONTROL, val)
    }
    fn set_proximity_gain(&mut self, gain: u8) -> Result<(), Box<dyn Error>> {
        let mut val = self.rb(REG_CONTROL)?;
        val &= 0b11110011;
        val |= (gain & 0b11) << 2;
        self.wb(REG_CONTROL, val)
    }
    fn set_ambient_gain(&mut self, gain: u8) -> Result<(), Box<dyn Error>> {
        let mut val = self.rb(REG_CONTROL)?;
        val &= 0b11111100;
        val |= gain & 0b11;
        self.wb(REG_CONTROL, val)
    }
    // CONFIG2 (0x90): LED boost alanı [5:4]. Jest modunda LED 300%'e
    // çıkarılır ki fotodiyotlar el hareketini net ayırt etsin.
    fn set_led_boost(&mut self, boost: u8) -> Result<(), Box<dyn Error>> {
        let mut val = self.rb(REG_CONFIG2)?;
        val &= 0b11001111;
        val |= (boost & 0b11) << 4;
        self.wb(REG_CONFIG2, val)
    }
    // GCONF2 (0xA3): jest kazancı [6:5], jest LED akımı [4:3], bekleme [2:0].
    fn set_gesture_gain(&mut self, gain: u8) -> Result<(), Box<dyn Error>> {
        let mut val = self.rb(REG_GCONF2)?;
        val &= 0b10011111;
        val |= (gain & 0b11) << 5;
        self.wb(REG_GCONF2, val)
    }
    fn set_gesture_led_drive(&mut self, drive: u8) -> Result<(), Box<dyn Error>> {
        let mut val = self.rb(REG_GCONF2)?;
        val &= 0b11100111;
        val |= (drive & 0b11) << 3;
        self.wb(REG_GCONF2, val)
    }
    fn set_gesture_wait_time(&mut self, t: u8) -> Result<(), Box<dyn Error>> {
        let mut val = self.rb(REG_GCONF2)?;
        val &= 0b11111000;
        val |= t & 0b111;
        self.wb(REG_GCONF2, val)
    }
    // GCONF4 (0xAB): jest kesme etkin bit1, jest modu bit0.
    fn set_gesture_int_enable(&mut self, enable: bool) -> Result<(), Box<dyn Error>> {
        let mut val = self.rb(REG_GCONF4)?;
        val &= 0b11111101;
        if enable {
            val |= 0b10;
        }
        self.wb(REG_GCONF4, val)
    }
    fn set_gesture_mode(&mut self, enable: bool) -> Result<(), Box<dyn Error>> {
        let mut val = self.rb(REG_GCONF4)?;
        val &= 0b11111110;
        if enable {
            val |= 1;
        }
        self.wb(REG_GCONF4, val)
    }

    fn reset_gesture_parameters(&mut self) {
        self.gdata = GestureData::default();
        self.ud_delta = 0.0;
        self.lr_delta = 0.0;
        self.ud_count = 0;
        self.lr_count = 0;
        self.near_count = 0;
        self.far_count = 0;
        self.gesture_state = 0;
        self.gesture_motion = DIR_NONE;
    }

    // Jest motorunu açar (Python'daki enableGestureSensor).
    // Bekleme/yakınlık/jest bitlerini ENABLE kaydında yakar.
    fn enable_gesture_sensor(&mut self) -> Result<(), Box<dyn Error>> {
        self.reset_gesture_parameters();
        self.wb(REG_WTIME, 0xff)?;
        self.wb(REG_PPULSE, 0x89)?;
        self.set_led_boost(3)?;
        self.set_gesture_int_enable(true)?;
        self.set_gesture_mode(true)?;
        self.set_mode(0, true)?; // güç
        self.set_mode(3, true)?; // bekleme
        self.set_mode(2, true)?; // yakınlık
        self.set_mode(6, true)?; // jest
        Ok(())
    }

    // GSTATUS kaydındaki GVALID biti: FIFO'da yeni jest verisi var mı?
    fn is_gesture_available(&mut self) -> Result<bool, Box<dyn Error>> {
        let val = self.rb(REG_GSTATUS)?;
        Ok(val & 0b1 == 1)
    }

    // FIFO'daki ham U/D/L/R değerlerinden ilk ve son eşik-üstü ölçümleri
    // bulur, U-D ve L-R oran deltalarnı günceller. Yakın/uzun hareket
    // algılanırsa true döner. Python paketinin processGestureData
    // işlevinin doğrudan çevirisi.
    fn process_gesture_data(&mut self) -> bool {
        // 4 parçadan az veri yön kararı için yetersizdir.
        if self.gdata.total_gestures <= 4 {
            return false;
        }
        if self.gdata.total_gestures > 32 {
            return false;
        }

        // Eşik üstü İLK ölçümü bul (dört kanal da THRESHOLD_OUT üzerinde olmalı).
        let t = self.gdata.total_gestures;
        let mut first: Option<(u8, u8, u8, u8)> = None;
        for i in 0..t {
            if self.gdata.u_data[i] > GESTURE_THRESHOLD_OUT
                && self.gdata.d_data[i] > GESTURE_THRESHOLD_OUT
                && self.gdata.l_data[i] > GESTURE_THRESHOLD_OUT
                && self.gdata.r_data[i] > GESTURE_THRESHOLD_OUT
            {
                first = Some((
                    self.gdata.u_data[i],
                    self.gdata.d_data[i],
                    self.gdata.l_data[i],
                    self.gdata.r_data[i],
                ));
                break;
            }
        }
        let (u_first, d_first, l_first, r_first) = match first {
            Some(v) => v,
            None => return false,
        };

        // Eşik üstü SON ölçümü bul.
        let mut last: Option<(u8, u8, u8, u8)> = None;
        for i in (0..t).rev() {
            if self.gdata.u_data[i] > GESTURE_THRESHOLD_OUT
                && self.gdata.d_data[i] > GESTURE_THRESHOLD_OUT
                && self.gdata.l_data[i] > GESTURE_THRESHOLD_OUT
                && self.gdata.r_data[i] > GESTURE_THRESHOLD_OUT
            {
                last = Some((
                    self.gdata.u_data[i],
                    self.gdata.d_data[i],
                    self.gdata.l_data[i],
                    self.gdata.r_data[i],
                ));
                break;
            }
        }
        let (u_last, d_last, l_last, r_last) = match last {
            Some(v) => v,
            None => return false,
        };

        // İlk/son ölçüm çiftlerinin U-D ve L-R yüzdesel oranları.
        let ud_ratio_first = ((u_first - d_first) as f64 * 100.0) / (u_first + d_first) as f64;
        let lr_ratio_first = ((l_first - r_first) as f64 * 100.0) / (l_first + r_first) as f64;
        let ud_ratio_last = ((u_last - d_last) as f64 * 100.0) / (u_last + d_last) as f64;
        let lr_ratio_last = ((l_last - r_last) as f64 * 100.0) / (l_last + r_last) as f64;

        let ud_delta = ud_ratio_last - ud_ratio_first;
        let lr_delta = lr_ratio_last - lr_ratio_first;
        self.ud_delta += ud_delta;
        self.lr_delta += lr_delta;

        // U/D yönü: duyarlılık eşiğini geçen birikimli delta.
        if self.ud_delta >= GESTURE_SENSITIVITY_1 {
            self.ud_count = 1;
        } else if self.ud_delta <= -GESTURE_SENSITIVITY_1 {
            self.ud_count = -1;
        } else {
            self.ud_count = 0;
        }
        // L/R yönü.
        if self.lr_delta >= GESTURE_SENSITIVITY_1 {
            self.lr_count = 1;
        } else if self.lr_delta <= -GESTURE_SENSITIVITY_1 {
            self.lr_count = -1;
        } else {
            self.lr_count = 0;
        }

        // Yön belirlenemediyse yakın/uzun hareket incelenir: iki eksen
        // de ikinci duyarlılığın altındaysa ve deltalar sabitse el yaklaşıyor
        // (NEAR), değişiyorsa uzaklaşıyor (FAR) sayılır.
        if self.ud_count == 0 && self.lr_count == 0 {
            if ud_delta.abs() < GESTURE_SENSITIVITY_2 && lr_delta.abs() < GESTURE_SENSITIVITY_2 {
                if ud_delta == 0.0 && lr_delta == 0.0 {
                    self.near_count += 1;
                } else {
                    self.far_count += 1;
                }
                if self.near_count >= 10 && self.far_count >= 2 {
                    if ud_delta == 0.0 && lr_delta == 0.0 {
                        self.gesture_state = STATE_NEAR;
                    } else {
                        self.gesture_state = STATE_FAR;
                    }
                    return true;
                }
            }
        } else {
            // Yön adayı varken küçük salınımlar sayaçları sıfırlayabilir;
            // Python paketiyle aynı davranış korunur.
            if ud_delta.abs() < GESTURE_SENSITIVITY_2 && lr_delta.abs() < GESTURE_SENSITIVITY_2 {
                if ud_delta == 0.0 && lr_delta == 0.0 {
                    self.near_count += 1;
                }
                if self.near_count >= 10 {
                    self.ud_count = 0;
                    self.lr_count = 0;
                    self.ud_delta = 0.0;
                    self.lr_delta = 0.0;
                }
            }
        }
        false
    }

    // Birikmiş delta ve sayaçlardan yön kararını üretir.
    // Python paketinin decodeGesture işlevinin doğrudan çevirisi.
    fn decode_gesture(&mut self) -> bool {
        if self.gesture_state == STATE_NEAR {
            self.gesture_motion = DIR_NEAR;
            return true;
        }
        if self.gesture_state == STATE_FAR {
            self.gesture_motion = DIR_FAR;
            return true;
        }
        let (ud, lr) = (self.ud_count, self.lr_count);
        self.gesture_motion = match (ud, lr) {
            (-1, 0) => DIR_UP,
            (1, 0) => DIR_DOWN,
            (0, 1) => DIR_RIGHT,
            (0, -1) => DIR_LEFT,
            (-1, 1) => {
                if self.ud_delta.abs() > self.lr_delta.abs() {
                    DIR_UP
                } else {
                    DIR_DOWN
                }
            }
            (1, -1) => {
                if self.ud_delta.abs() > self.lr_delta.abs() {
                    DIR_DOWN
                } else {
                    DIR_LEFT
                }
            }
            (-1, -1) => {
                if self.ud_delta.abs() > self.lr_delta.abs() {
                    DIR_UP
                } else {
                    DIR_LEFT
                }
            }
            (1, 1) => {
                if self.ud_delta.abs() > self.lr_delta.abs() {
                    DIR_DOWN
                } else {
                    DIR_RIGHT
                }
            }
            _ => return false,
        };
        true
    }

    // FIFO'daki veriyi okuyup yön kararını döndürür.
    // GVALID düştükçe döngü devam eder: bir el hareketi FIFO'ya birkaç
    // bölge halinde düşer, hepsi toplanmadan karar verilmez.
    fn read_gesture(&mut self) -> Result<u8, Box<dyn Error>> {
        let mode = self.rb(REG_ENABLE)?;
        if mode & 0b01000001 != 0b01000001 || !self.is_gesture_available()? {
            return Ok(DIR_NONE);
        }
        while self.is_gesture_available()? {
            let fifo_level = self.rb(REG_GFLVL)? as usize;
            if fifo_level > 0 {
                // FIFO'daki her giriş 4 bayt: U, D, L, R.
                let mut chunk = [0u8; 4];
                let mut got = 0usize;
                for _ in 0..fifo_level {
                    self.i2c.block_read(REG_GFIFO_U, &mut chunk)?;
                    // Python paketi 32'lik diziyi taşmayı gözetmeden doldurur;
                    // burada sınır kontrolüyle yazıyoruz (FIFO en fazla 32 derin).
                    if self.gdata.index < 32 {
                        self.gdata.u_data[self.gdata.index] = chunk[0];
                        self.gdata.d_data[self.gdata.index] = chunk[1];
                        self.gdata.l_data[self.gdata.index] = chunk[2];
                        self.gdata.r_data[self.gdata.index] = chunk[3];
                        self.gdata.index += 1;
                        self.gdata.total_gestures += 1;
                    }
                    got += 4;
                }
                if got >= 4 {
                    if self.process_gesture_data() {
                        let _ = self.decode_gesture();
                    }
                    self.gdata.index = 0;
                    self.gdata.total_gestures = 0;
                }
            }
            // Sonraki FIFO bölgesini beklemek için kısa dur.
            sleep(TIME_FIFO_PAUSE);
        }
        sleep(TIME_FIFO_PAUSE);
        self.decode_gesture();
        let motion = self.gesture_motion;
        self.reset_gesture_parameters();
        Ok(motion)
    }
}

// Jest -> (etiket, köprü eylemi) eşlemesi (Python'dakiyle aynı).
fn gesture_map(motion: u8) -> Option<(&'static str, &'static str)> {
    match motion {
        DIR_RIGHT => Some(("SAĞ", "NAV_NEXT")),
        DIR_LEFT => Some(("SOL", "NAV_PREV")),
        DIR_UP => Some(("YUKARI", "TOGGLE_TERMINAL")),
        DIR_DOWN => Some(("AŞAĞI", "FORCE_REFRESH")),
        _ => None,
    }
}

fn main() {
    let mut apds: Option<Apds9960> = None;
    let mut last_sent = Instant::now();
    let mut last_hb = Instant::now();
    let mut last_label = "YOK".to_string();
    let mut last_action = "-".to_string();

    loop {
        // Sensör bağlı değilse kurmayı dene; hata alırsak kısa bekleyip
        // yeniden deneyiz (Python'daki otomatik yeniden bağlanma ile aynı).
        if apds.is_none() {
            match Apds9960::new() {
                Ok(mut s) => {
                    // Kurulum başarılı: jest motorunu aç.
                    if let Err(err) = s.enable_gesture_sensor() {
                        println!("[APDS-9960] I2C bağlantı hatası (1.5s sonra tekrar): {}", err);
                        push_dev_log(
                            "error",
                            &format!("I2C bağlantı hatası (1.5s sonra tekrar): {}", err),
                            json!({"bus": "I2C-1 (0x39)", "status": "RECONNECTING"}),
                        );
                        sleep(Duration::from_millis(1500));
                        continue;
                    }
                    let msg = "I2C (0x39) jest algılama aktif";
                    println!("[APDS-9960] {}...", msg);
                    push_dev_log(
                        "ok",
                        msg,
                        json!({"bus": "I2C-1 (0x39)", "last_gesture": last_label, "last_action": last_action}),
                    );
                    last_hb = Instant::now();
                    apds = Some(s);
                }
                Err(err) => {
                    println!("[APDS-9960] I2C bağlantı hatası (1.5s sonra tekrar): {}", err);
                    push_dev_log(
                        "error",
                        &format!("I2C bağlantı hatası (1.5s sonra tekrar): {}", err),
                        json!({"bus": "I2C-1 (0x39)", "status": "RECONNECTING"}),
                    );
                    sleep(Duration::from_millis(1500));
                    continue;
                }
            }
        }

        let s = apds.as_mut().unwrap();
        match s.is_gesture_available() {
            Ok(true) => {
                match s.read_gesture() {
                    Ok(motion) => {
                        if let Some((label, action)) = gesture_map(motion) {
                            // Titreşim ve çift sayımı önlemek için aynı yönde
                            // eylemler arasında en az DEBOUNCE_SEC beklenir.
                            if last_sent.elapsed().as_secs_f64() >= DEBOUNCE_SEC {
                                last_label = label.to_string();
                                last_action = action.to_string();
                                let msg = format!("Jest: {} -> {}", label, action);
                                println!("[APDS-9960] {}", msg);
                                send_action(action);
                                push_dev_log(
                                    "ok",
                                    &msg,
                                    json!({"bus": "I2C-1 (0x39)", "last_gesture": label, "last_action": action}),
                                );
                                last_sent = Instant::now();
                            }
                        } else if motion != DIR_NONE {
                            // Eşlenmemiş yön kodu (yakın/uzun vb.) günlüğe düşer.
                            push_dev_log(
                                "info",
                                &format!("Ham jest kodu: {}", motion),
                                json!({"bus": "I2C-1 (0x39)", "last_gesture": motion.to_string(), "last_action": last_action}),
                            );
                        }
                    }
                    Err(err) => {
                        // I2C okuma hatası: bağlantıyı kapat, yeniden kur.
                        println!("[APDS-9960] I2C okuma hatası (yeniden başlatılıyor): {}", err);
                        push_dev_log(
                            "warn",
                            &format!("I2C okuma hatası (yeniden başlatılıyor): {}", err),
                            json!({"bus": "I2C-1 (0x39)", "status": "RECONNECTING"}),
                        );
                        apds = None;
                        sleep(Duration::from_secs(1));
                        continue;
                    }
                }
            }
            Ok(false) => {}
            Err(err) => {
                println!("[APDS-9960] I2C okuma hatası (yeniden başlatılıyor): {}", err);
                push_dev_log(
                    "warn",
                    &format!("I2C okuma hatası (yeniden başlatılıyor): {}", err),
                    json!({"bus": "I2C-1 (0x39)", "status": "RECONNECTING"}),
                );
                apds = None;
                sleep(Duration::from_secs(1));
                continue;
            }
        }

        // Kalp atışı: en azından sensörün yaşadığını 5 saniyede bir belgeler.
        if last_hb.elapsed().as_secs_f64() >= HEARTBEAT_SEC {
            push_dev_log(
                "info",
                &format!("Dinleniyor (son jest: {})", last_label),
                json!({"bus": "I2C-1 (0x39)", "last_gesture": last_label, "last_action": last_action}),
            );
            last_hb = Instant::now();
        }

        sleep(Duration::from_millis(50));
    }
}

import time                    # Zaman ölçümü (monotonic) ve kısa bekleme (sleep) için
import smbus2                  # Raspberry Pi'ın I2C hattı üzerinden veri alışverişi yapan kütüphane
import requests                # Ayna backend'ine HTTP POST isteği atmak için
from apds9960.const import *   # Kütüphanedeki yön sabitlerini (APDS9960_DIR_RIGHT vb.) doğrudan içe aktarır
from apds9960 import APDS9960  # APDS-9960 sensörünü yöneten ana sınıf

# Sabit ayarlar
REMOTE_ACTION_URL = "http://127.0.0.1:5050/api/mirror/remote-action"  # Komutların gideceği backend adresi
DEBOUNCE_SEC = 0.5  # İki jest arasında en az yarım saniye bekle (yanlışlıkla çift tetiklemeyi önler)

# Sensörden gelen yön kodunu -> (Ekrana yazılacak Türkçe etiket, Backend'e gidecek komut) ikilisine eşler.
# Uzun if-elif zinciri yazmak yerine sözlük (dict) kullanmak daha temiz ve hızlıdır.
GESTURE_MAP = {
    APDS9960_DIR_RIGHT: ("SAĞ", "NAV_NEXT"),
    APDS9960_DIR_LEFT:  ("SOL", "NAV_PREV"),
    APDS9960_DIR_UP:    ("YUKARI", "TOGGLE_TERMINAL"),
    APDS9960_DIR_DOWN:  ("AŞAĞI", "FORCE_REFRESH"),
}


def send_action(action: str):
    """Seçilen komutu (ör. 'NAV_NEXT') JSON olarak backend'e gönderir."""
    try:
        requests.post(REMOTE_ACTION_URL, json={"action": action}, timeout=2)
    except requests.RequestException as err:
        # Backend kapalıysa program çökmesin, sadece hatayı yazdırıp sensörü dinlemeye devam etsin
        print(f"[APDS] Köprü hatası: {err}")


def main():
    # Raspberry Pi'daki 1 numaralı I2C hattını (Pin 3 ve Pin 5) açar
    bus = smbus2.SMBus(1)
    # Sensör nesnesini bu I2C hattına bağlar (kütüphane varsayılan olarak 0x39 adresini kullanır)
    apds = APDS9960(bus)
    # Sensörün içindeki kızılötesi LED'i ve jest (hareket) motorunu aktif eder
    apds.enableGestureSensor()
    print("[APDS-9960] I2C (0x39) jest algılama aktif...")

    # En son ne zaman komut gönderildiğini tutar (başlangıçta 0)
    last_sent = 0.0

    while True:
        # Sensörün kendi hafızasında (FIFO tamponunda) tamamlanmış bir el hareketi var mı?
        if apds.isGestureAvailable():
            # Hareketi oku (APDS9960_DIR_RIGHT, LEFT, UP, DOWN veya algılanamadıysa NONE döner)
            motion = apds.readGesture()
            # Şu anki sistem süresini al (sadece ileri akan güvenli sayaç)
            now = time.monotonic()

            # 1) Okunan hareket tanımlı 4 yönden biri mi? (NONE/NEAR/FAR gibi şeyleri ele)
            # 2) Son komuttan bu yana en az 0.5 saniye geçti mi?
            if motion in GESTURE_MAP and (now - last_sent) >= DEBOUNCE_SEC:
                # Sözlükteki ikiliyi (tuple) iki ayrı değişkene ayır (unpacking)
                label, action = GESTURE_MAP[motion]
                print(f"[APDS-9960] Jest: {label} -> {action}")
                send_action(action)
                # Bir sonraki 0.5 saniyelik bekleme için son gönderim zamanını güncelle
                last_sent = now

        # 50 milisaniye bekle: El hareketini kaçırmayacak kadar hızlı, işlemciyi %100 yormayacak kadar yavaş
        time.sleep(0.05)


if __name__ == "__main__":
    main()

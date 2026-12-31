import os
import sys
import time
import smbus2
import requests

# Dosya adı (apds9960.py) kurulu pip paketini gölgelemesin diye script klasörünü sys.path'ten çıkar
_self_dir = os.path.dirname(os.path.abspath(__file__))
sys.path = [p for p in sys.path if os.path.abspath(p or ".") != _self_dir]

from apds9960.const import *    # Yön ve LED boost sabitleri
from apds9960 import APDS9960   # Sensör sürücü sınıfı

# Algılanan el hareketinin gönderileceği yerel Rust köprüsü uç noktası
REMOTE_ACTION_URL = "http://127.0.0.1:5050/api/mirror/remote-action"
DEBOUNCE_SEC = 0.5              # Aynı jestin 500 ms içinde çift tetiklenmesini önler
GESTURE_MAP = {
    APDS9960_DIR_RIGHT: ("SAĞ", "NAV_NEXT"),
    APDS9960_DIR_LEFT: ("SOL", "NAV_PREV"),
    APDS9960_DIR_UP: ("YUKARI", "TOGGLE_TERMINAL"),
    APDS9960_DIR_DOWN: ("AŞAĞI", "FORCE_REFRESH"),
}


def send_action(action: str):
    # Eşlenen yön komutunu (NAV_NEXT vb.) Rust köprüsüne HTTP POST ile iletir
    try:
        requests.post(REMOTE_ACTION_URL, json={"action": action}, timeout=2)
    except requests.RequestException as err:
        print(f"[APDS] Köprü hatası: {err}")


def init_sensor():
    # I2C-1 veriyolu (/dev/i2c-1): BCM GPIO2=SDA (Pin 3), BCM GPIO3=SCL (Pin 5)
    bus = smbus2.SMBus(1)
    apds = APDS9960(bus)        # 0x39 adresindeki sensörle I2C register iletişimi
    apds.enableGestureSensor()  # Sensör içindeki IR LED + 4 yönlü fotodiyot motorunu açar
    # Varsayılan %300 boost ince jumper kabloda 3.3V hattını çökertip Errno 121 (NACK) veriyordu; %100 kararlı
    apds.setLEDBoost(APDS9960_LED_BOOST_100)
    return bus, apds


def main():
    bus, apds = None, None
    last_sent = 0.0
    consecutive_err = 0

    while True:
        if apds is None:
            try:
                bus, apds = init_sensor()
                consecutive_err = 0
                print("[APDS-9960] I2C (0x39) jest algılama aktif...")
            except Exception as err:
                print(f"[APDS-9960] I2C bağlantı hatası (0.5s sonra tekrar): {err}")
                time.sleep(0.5)
                continue

        try:
            now = time.monotonic()
            # Sensörün durum registerından FIFO'da yeni jest olup olmadığını kontrol et
            if apds.isGestureAvailable():
                motion = apds.readGesture()  # FIFO tamponundan yön kodunu oku
                consecutive_err = 0
                if motion in GESTURE_MAP and (now - last_sent) >= DEBOUNCE_SEC:
                    label, action = GESTURE_MAP[motion]
                    print(f"[APDS-9960] Jest: {label} -> {action}")
                    send_action(action)
                    last_sent = now
            else:
                consecutive_err = 0

            time.sleep(0.05)  # Saniyede ~20 sorgu (50 ms)

        except (OSError, IndexError, ValueError) as err:
            # İlk 2 geçici I2C hatasında tekrar dene; 3. hatada bus'ı kapatıp sensörü yeniden başlat
            consecutive_err += 1
            if consecutive_err < 3 and isinstance(err, OSError):
                time.sleep(0.05)
                continue
            print(f"[APDS-9960] I2C okuma hatası (yeniden başlatılıyor): {err}")
            try:
                if bus is not None:
                    bus.close()
            except Exception:
                pass
            bus, apds, consecutive_err = None, None, 0
            time.sleep(0.3)


if __name__ == "__main__":
    main()

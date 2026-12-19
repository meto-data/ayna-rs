import time
import board
import digitalio
import requests

# Uyku/uyanma komutunun gönderileceği yerel Rust köprüsü uç noktası
MIRROR_CFG_URL = "http://127.0.0.1:5050/api/config/mirror"
IDLE_TIMEOUT_SEC = 30
SAMPLE_HZ = 20                 # Saniyede 20 okuma (kısa hareket darbelerini kaçırmamak için)
SAMPLE_DT = 1.0 / SAMPLE_HZ    # 50 ms örnekleme aralığı


def set_sleeping(sleeping: bool):
    # Ekran uyku (True) veya uyanma (False) kararını Rust köprüsüne HTTP POST ile iletir
    try:
        requests.post(MIRROR_CFG_URL, json={"sleeping": sleeping}, timeout=2)
        print(f"[PIR] Ekran -> {'UYKU (30s hareketsizlik)' if sleeping else 'UYANIK (hareket algılandı)'}")
    except requests.RequestException as err:
        print(f"[PIR] Köprü hatası: {err}")


def main():
    # BCM GPIO23 = Fiziksel Pin 16 (Blinka üzerinden Linux gpiod'a bağlanır)
    pin = digitalio.DigitalInOut(board.D23) 
    pin.direction = digitalio.Direction.INPUT
    pin.pull = None

    last_motion = time.monotonic()  # Geri gitmeyen sayaç ile son hareket zamanı
    is_sleeping = False
    set_sleeping(False)
    print("[PIR] GPIO23 (Pin 16) dinleniyor...")

    try:
        while True:
            hits = 0
            for _ in range(SAMPLE_HZ): # 1 saniyede 20 kez algılamaya çalışıyor
                # Sensörden veri okuma: 3.3V HIGH -> hareket var (True), 0V LOW -> yok (False)
                if pin.value:
                    hits += 1
                    last_motion = time.monotonic()
                    if is_sleeping:
                        set_sleeping(False)
                        is_sleeping = False 
                time.sleep(SAMPLE_DT) # 1/20 = 0.05

            # 1 saniyelik pencerede hareket yoksa ve 30 sn dolduysa ekranı uyut
            if not is_sleeping and hits == 0 and (time.monotonic() - last_motion) >= IDLE_TIMEOUT_SEC:
                set_sleeping(True)
                is_sleeping = True
    finally:
        # Çıkışta GPIO pinini serbest bırak
        pin.deinit()


if __name__ == "__main__":
    main()

import time
import board
import digitalio
import requests

# Uyku/uyanma komutunun gönderileceği yerel Rust köprüsü uç noktası
MIRROR_CFG_URL = "http://127.0.0.1:5050/api/config/mirror"
IDLE_TIMEOUT_SEC = 30
SAMPLE_HZ = 20                 # Saniyede 20 okuma (kısa hareket darbelerini kaçırmamak için)
SAMPLE_DT = 1.0 / SAMPLE_HZ    # 50 ms örnekleme aralığı


def bridge_is_awake():
    try:
        resp = requests.get(MIRROR_CFG_URL, timeout=0.8)
        if resp.ok:
            return resp.json().get("settings", {}).get("sleeping") is False
    except requests.RequestException:
        pass
    return False


def set_sleeping(sleeping: bool):
    try:
        resp = requests.post(MIRROR_CFG_URL, json={"sleeping": sleeping}, timeout=2)
        if sleeping and resp.ok:
            data = resp.json()
            if data.get("suppressed"):
                retry = float(data.get("retry_in_sec", IDLE_TIMEOUT_SEC))
                retry = max(1.0, min(IDLE_TIMEOUT_SEC, retry))
                print(f"[PIR] Uyku ertelendi (aktif giriş; {retry:.0f}s sonra tekrar kontrol)")
                return retry
        print(f"[PIR] Ekran -> {'UYKU (30s hareketsizlik)' if sleeping else 'UYANIK (hareket algılandı)'}")
        return None
    except requests.RequestException as err:
        print(f"[PIR] Köprü hatası: {err}")
        return False


def main():
    pin = digitalio.DigitalInOut(board.D23)
    pin.direction = digitalio.Direction.INPUT
    pin.pull = None

    last_motion = time.monotonic()
    is_sleeping = False
    sleep_poll_tick = 0
    set_sleeping(False)
    print("[PIR] GPIO23 (Pin 16) dinleniyor...")

    try:
        while True:
            hits = 0
            for _ in range(SAMPLE_HZ):
                if pin.value:
                    hits += 1
                    last_motion = time.monotonic()
                    if is_sleeping:
                        set_sleeping(False)
                        is_sleeping = False
                        sleep_poll_tick = 0
                time.sleep(SAMPLE_DT)

            if is_sleeping:
                sleep_poll_tick += 1
                if sleep_poll_tick >= 3:
                    sleep_poll_tick = 0
                    if bridge_is_awake():
                        is_sleeping = False
                        last_motion = time.monotonic()
                        print("[PIR] Dışarıdan uyandırıldı; 30s sayaç sıfırlandı")

            if not is_sleeping and hits == 0 and (time.monotonic() - last_motion) >= IDLE_TIMEOUT_SEC:
                result = set_sleeping(True)
                if isinstance(result, float):
                    last_motion = time.monotonic() - (IDLE_TIMEOUT_SEC - result)
                elif result is None:
                    is_sleeping = True
                    sleep_poll_tick = 0
    finally:
        pin.deinit()


if __name__ == "__main__":
    main()

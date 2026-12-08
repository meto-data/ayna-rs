import time
import board
import digitalio
import requests

MIRROR_CFG_URL = "http://127.0.0.1:5050/api/config/mirror"
DEV_LOG_URL = "http://127.0.0.1:5050/api/dev/sensor-log"
PIR_PIN_NAME = "GPIO23 (Pin 16)"
IDLE_TIMEOUT_SEC = 30
SAMPLE_HZ = 20        # 50 ms aralıkla örnekleme (kısa hareket darbelerini kaçırmaz)
SAMPLE_DT = 1.0 / SAMPLE_HZ


def push_dev_log(level: str, message: str, state: dict):
    try:
        requests.post(
            DEV_LOG_URL,
            json={
                "sensor": "pir",
                "level": level,
                "message": message,
                "state": state,
            },
            timeout=0.8,
        )
    except requests.RequestException:
        pass


def set_sleeping(sleeping: bool, idle_sec: float):
    try:
        requests.post(MIRROR_CFG_URL, json={"sleeping": sleeping}, timeout=2)
        msg = f"Ekran durumu -> {'UYKU (30s hareketsizlik)' if sleeping else 'UYANIK (hareket algılandı)'}"
        print(f"[PIR] {msg}")
        push_dev_log(
            "warn" if sleeping else "ok",
            msg,
            {
                "pin": PIR_PIN_NAME,
                "raw": 0 if sleeping else 1,
                "sleeping": sleeping,
                "idle_sec": round(idle_sec, 1),
                "timeout_sec": IDLE_TIMEOUT_SEC,
            },
        )
    except requests.RequestException as err:
        print(f"[PIR] Köprü hatası: {err}")


def main():
    pin = digitalio.DigitalInOut(board.D23)
    pin.direction = digitalio.Direction.INPUT
    pin.pull = None

    last_motion = time.monotonic()
    is_sleeping = False
    # Başlangıçta ekranın uyku modunda kilitli kalmaması için uyanık duruma çek
    set_sleeping(False, 0.0)
    print(f"[PIR] {PIR_PIN_NAME} dinleniyor (zaman aşımı: {IDLE_TIMEOUT_SEC} sn)...")

    try:
        while True:
            hits = 0
            last_raw = 0
            for _ in range(SAMPLE_HZ):
                raw = 1 if pin.value else 0
                last_raw = raw
                if raw:
                    hits += 1
                    last_motion = time.monotonic()
                    if is_sleeping:
                        set_sleeping(False, 0.0)
                        is_sleeping = False
                time.sleep(SAMPLE_DT)

            now = time.monotonic()
            idle_sec = 0.0 if hits > 0 else round(now - last_motion, 1)
            if not is_sleeping and hits == 0 and idle_sec >= IDLE_TIMEOUT_SEC:
                set_sleeping(True, idle_sec)
                is_sleeping = True

            if hits > 0:
                state_label = f"HAREKET ({hits}/{SAMPLE_HZ})"
                lvl = "ok"
            elif is_sleeping:
                state_label = f"UYKUDA ({idle_sec:.0f}s)"
                lvl = "warn"
            else:
                state_label = f"BEKLEME ({idle_sec:.0f}/{IDLE_TIMEOUT_SEC}s)"
                lvl = "info"

            push_dev_log(
                lvl,
                f"{PIR_PIN_NAME}={last_raw} | {state_label}",
                {
                    "pin": PIR_PIN_NAME,
                    "raw": last_raw,
                    "hits": hits,
                    "sleeping": is_sleeping,
                    "idle_sec": idle_sec,
                    "timeout_sec": IDLE_TIMEOUT_SEC,
                },
            )
    finally:
        pin.deinit()


if __name__ == "__main__":
    main()

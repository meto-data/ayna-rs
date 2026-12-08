import time
import RPi.GPIO as GPIO
import requests

MIRROR_CFG_URL = "http://127.0.0.1:5050/api/config/mirror"
DEV_LOG_URL = "http://127.0.0.1:5050/api/dev/sensor-log"
PIR_PIN = 17
IDLE_TIMEOUT_SEC = 30
POLL_SEC = 0.5
HEARTBEAT_SEC = 1.0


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
                "pin": f"GPIO{PIR_PIN}",
                "raw": 0 if sleeping else 1,
                "sleeping": sleeping,
                "idle_sec": round(idle_sec, 1),
                "timeout_sec": IDLE_TIMEOUT_SEC,
            },
        )
    except requests.RequestException as err:
        print(f"[PIR] Köprü hatası: {err}")


def main():
    GPIO.setmode(GPIO.BCM)
    GPIO.setup(PIR_PIN, GPIO.IN, pull_up_down=GPIO.PUD_DOWN)

    last_motion = time.monotonic()
    last_log = 0.0
    is_sleeping = False
    print(f"[PIR] GPIO{PIR_PIN} dinleniyor (zaman aşımı: {IDLE_TIMEOUT_SEC} sn)...")
    push_dev_log(
        "info",
        f"GPIO{PIR_PIN} dinleme başladı (zaman aşımı: {IDLE_TIMEOUT_SEC} sn)",
        {
            "pin": f"GPIO{PIR_PIN}",
            "raw": 0,
            "sleeping": False,
            "idle_sec": 0.0,
            "timeout_sec": IDLE_TIMEOUT_SEC,
        },
    )

    try:
        while True:
            now = time.monotonic()
            raw = int(GPIO.input(PIR_PIN))
            if raw:
                last_motion = now
                if is_sleeping:
                    set_sleeping(False, 0.0)
                    is_sleeping = False
            else:
                idle_sec = now - last_motion
                if not is_sleeping and idle_sec >= IDLE_TIMEOUT_SEC:
                    set_sleeping(True, idle_sec)
                    is_sleeping = True

            if (now - last_log) >= HEARTBEAT_SEC:
                idle_sec = 0.0 if raw else round(now - last_motion, 1)
                state_label = "HAREKET VAR" if raw else ("UYKUDA" if is_sleeping else f"BEKLEME ({idle_sec:.0f}/{IDLE_TIMEOUT_SEC}s)")
                push_dev_log(
                    "ok" if raw else ("warn" if is_sleeping else "info"),
                    f"GPIO{PIR_PIN}={raw} | {state_label}",
                    {
                        "pin": f"GPIO{PIR_PIN}",
                        "raw": raw,
                        "sleeping": is_sleeping,
                        "idle_sec": idle_sec,
                        "timeout_sec": IDLE_TIMEOUT_SEC,
                    },
                )
                last_log = now

            time.sleep(POLL_SEC)
    finally:
        GPIO.cleanup()


if __name__ == "__main__":
    main()

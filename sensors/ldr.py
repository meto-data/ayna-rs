from collections import deque
import time
import RPi.GPIO as GPIO
import requests

MIRROR_CFG_URL = "http://127.0.0.1:5050/api/config/mirror"
DEV_LOG_URL = "http://127.0.0.1:5050/api/dev/sensor-log"
LDR_PIN = 11          # BCM GPIO11 (Fiziksel Pin 23)
DARK_STATE = 1        # LM393 modüllerinde karanlık = 1 (HIGH), aydınlık = 0 (LOW)
BRIGHT_NIGHT = 50     # Karanlıkta %50 parlaklık
BRIGHT_DAY = 100      # Aydınlıkta %100 parlaklık
SAMPLE_WINDOW = 5     # Son 5 ölçüm (5 sn) çoğunluk oylaması
POLL_SEC = 1.0        # Her 1 saniyede bir ölçüm ve canlı log


def push_dev_log(level: str, message: str, state: dict):
    try:
        requests.post(
            DEV_LOG_URL,
            json={
                "sensor": "ldr",
                "level": level,
                "message": message,
                "state": state,
            },
            timeout=0.8,
        )
    except requests.RequestException:
        pass


def set_brightness(level: int):
    try:
        requests.post(MIRROR_CFG_URL, json={"brightness": level}, timeout=2)
        print(f"[LDR] Parlaklık -> %{level}")
    except requests.RequestException as err:
        print(f"[LDR] Köprü hatası: {err}")


def main():
    GPIO.setmode(GPIO.BCM)
    GPIO.setup(LDR_PIN, GPIO.IN)

    samples = deque(maxlen=SAMPLE_WINDOW)
    current_level = None
    print(f"[LDR] GPIO{LDR_PIN} ışık takibi aktif...")

    try:
        while True:
            raw = int(GPIO.input(LDR_PIN))
            is_dark = 1 if raw == DARK_STATE else 0
            samples.append(is_dark)

            changed = False
            if len(samples) == SAMPLE_WINDOW:
                target = BRIGHT_NIGHT if sum(samples) >= (SAMPLE_WINDOW // 2 + 1) else BRIGHT_DAY
                if target != current_level:
                    set_brightness(target)
                    current_level = target
                    changed = True

            level_now = current_level if current_level is not None else (BRIGHT_NIGHT if is_dark else BRIGHT_DAY)
            mode_txt = "KARANLIK" if is_dark else "AYDINLIK"
            msg = f"GPIO{LDR_PIN}={raw} ({mode_txt}) | Pencere {sum(samples)}/{len(samples)} | Parlaklık %{level_now}"
            if changed:
                msg = f"DEĞİŞTİ -> Parlaklık %{level_now} | " + msg

            push_dev_log(
                "warn" if changed else ("info" if is_dark else "ok"),
                msg,
                {
                    "pin": f"GPIO{LDR_PIN}",
                    "raw": raw,
                    "is_dark": bool(is_dark),
                    "brightness": level_now,
                    "dark_samples": sum(samples),
                    "window": len(samples),
                },
            )
            time.sleep(POLL_SEC)
    finally:
        GPIO.cleanup()


if __name__ == "__main__":
    main()

import time
import RPi.GPIO as GPIO
import requests

MIRROR_CFG_URL = "http://127.0.0.1:5050/api/config/mirror"
PIR_PIN = 17
IDLE_TIMEOUT_SEC = 120
POLL_SEC = 0.5


def set_sleeping(sleeping: bool):
    try:
        requests.post(MIRROR_CFG_URL, json={"sleeping": sleeping}, timeout=2)
        print(f"[PIR] Ekran durumu -> {'UYKU' if sleeping else 'UYANIK'}")
    except requests.RequestException as err:
        print(f"[PIR] Köprü hatası: {err}")


def main():
    GPIO.setmode(GPIO.BCM)
    GPIO.setup(PIR_PIN, GPIO.IN)

    last_motion = time.monotonic()
    is_sleeping = False
    print(f"[PIR] GPIO{PIR_PIN} dinleniyor (zaman aşımı: {IDLE_TIMEOUT_SEC} sn)...")

    try:
        while True:
            if GPIO.input(PIR_PIN):
                last_motion = time.monotonic()
                if is_sleeping:
                    set_sleeping(False)
                    is_sleeping = False
            else:
                if not is_sleeping and (time.monotonic() - last_motion) >= IDLE_TIMEOUT_SEC:
                    set_sleeping(True)
                    is_sleeping = True

            time.sleep(POLL_SEC)
    finally:
        GPIO.cleanup()


if __name__ == "__main__":
    main()

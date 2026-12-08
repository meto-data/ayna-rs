import os
import sys
import time
import smbus2
import requests

# Dosya adı (apds9960.py) yüklü apds9960 paketini gölgelemesin diye script dizinini sys.path'ten çıkar
_self_dir = os.path.dirname(os.path.abspath(__file__))
sys.path = [p for p in sys.path if os.path.abspath(p or ".") != _self_dir]

from apds9960.const import *
from apds9960 import APDS9960

REMOTE_ACTION_URL = "http://127.0.0.1:5050/api/mirror/remote-action"
DEV_LOG_URL = "http://127.0.0.1:5050/api/dev/sensor-log"
DEBOUNCE_SEC = 0.5
HEARTBEAT_SEC = 5.0

GESTURE_MAP = {
    APDS9960_DIR_RIGHT: ("SAĞ", "NAV_NEXT"),
    APDS9960_DIR_LEFT: ("SOL", "NAV_PREV"),
    APDS9960_DIR_UP: ("YUKARI", "TOGGLE_TERMINAL"),
    APDS9960_DIR_DOWN: ("AŞAĞI", "FORCE_REFRESH"),
}


def push_dev_log(level: str, message: str, state: dict):
    try:
        requests.post(
            DEV_LOG_URL,
            json={
                "sensor": "apds9960",
                "level": level,
                "message": message,
                "state": state,
            },
            timeout=0.8,
        )
    except requests.RequestException:
        pass


def send_action(action: str):
    try:
        requests.post(REMOTE_ACTION_URL, json={"action": action}, timeout=2)
    except requests.RequestException as err:
        print(f"[APDS] Köprü hatası: {err}")


def init_sensor():
    bus = smbus2.SMBus(1)
    apds = APDS9960(bus)
    apds.enableGestureSensor()
    return bus, apds


def main():
    bus = None
    apds = None
    last_sent = 0.0
    last_hb = 0.0
    last_label = "YOK"
    last_action = "-"

    while True:
        if apds is None:
            try:
                bus, apds = init_sensor()
                msg = "I2C (0x39) jest algılama aktif"
                print(f"[APDS-9960] {msg}...")
                push_dev_log(
                    "ok",
                    msg,
                    {"bus": "I2C-1 (0x39)", "last_gesture": last_label, "last_action": last_action},
                )
                last_hb = time.monotonic()
            except Exception as err:
                msg = f"I2C bağlantı hatası (1.5s sonra tekrar): {err}"
                print(f"[APDS-9960] {msg}")
                push_dev_log("error", msg, {"bus": "I2C-1 (0x39)", "status": "RECONNECTING"})
                time.sleep(1.5)
                continue

        try:
            now = time.monotonic()
            if apds.isGestureAvailable():
                motion = apds.readGesture()
                if motion in GESTURE_MAP and (now - last_sent) >= DEBOUNCE_SEC:
                    label, action = GESTURE_MAP[motion]
                    last_label = label
                    last_action = action
                    msg = f"Jest: {label} -> {action}"
                    print(f"[APDS-9960] {msg}")
                    send_action(action)
                    push_dev_log(
                        "ok",
                        msg,
                        {"bus": "I2C-1 (0x39)", "last_gesture": label, "last_action": action},
                    )
                    last_sent = now
                elif motion != APDS9960_DIR_NONE:
                    push_dev_log(
                        "info",
                        f"Ham jest kodu: {motion}",
                        {"bus": "I2C-1 (0x39)", "last_gesture": str(motion), "last_action": last_action},
                    )

            if (now - last_hb) >= HEARTBEAT_SEC:
                push_dev_log(
                    "info",
                    f"Dinleniyor (son jest: {last_label})",
                    {"bus": "I2C-1 (0x39)", "last_gesture": last_label, "last_action": last_action},
                )
                last_hb = now

            time.sleep(0.05)

        except OSError as err:
            msg = f"I2C okuma hatası (yeniden başlatılıyor): {err}"
            print(f"[APDS-9960] {msg}")
            push_dev_log("warn", msg, {"bus": "I2C-1 (0x39)", "status": "RECONNECTING"})
            try:
                if bus is not None:
                    bus.close()
            except Exception:
                pass
            bus = None
            apds = None
            time.sleep(1.0)


if __name__ == "__main__":
    main()

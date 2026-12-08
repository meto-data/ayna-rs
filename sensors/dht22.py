import json
import os
import time
import board
import adafruit_dht
import requests

BRIDGE_URL = "http://127.0.0.1:5050/api/sensor/temperature"
DEV_LOG_URL = "http://127.0.0.1:5050/api/dev/sensor-log"
STATE_FILE = "/tmp/ayna_dht22.json"
READ_INTERVAL_SEC = 5


def push_dev_log(level: str, message: str, state: dict):
    try:
        requests.post(
            DEV_LOG_URL,
            json={
                "sensor": "dht22",
                "level": level,
                "message": message,
                "state": state,
            },
            timeout=0.8,
        )
    except requests.RequestException:
        pass


def main():
    dht = adafruit_dht.DHT22(board.D4, use_pulseio=False)
    print("[DHT22] GPIO4 üzerinden başlatıldı...")
    push_dev_log("info", "GPIO4 üzerinden başlatıldı", {"pin": "GPIO4", "status": "INIT"})

    while True:
        try:
            temp = dht.temperature
            hum = dht.humidity

            if temp is not None and hum is not None:
                payload = {
                    "status": "OK",
                    "temperature": round(float(temp), 1),
                    "humidity": round(float(hum), 1),
                    "unit": "°C",
                    "pin": "GPIO4",
                    "model": "DHT22",
                }

                tmp = STATE_FILE + ".tmp"
                with open(tmp, "w", encoding="utf-8") as f:
                    json.dump(payload, f)
                os.replace(tmp, STATE_FILE)

                try:
                    requests.post(BRIDGE_URL, json=payload, timeout=2)
                except requests.RequestException:
                    pass

                msg = f"{payload['temperature']}°C | %{payload['humidity']} nem"
                print(f"[DHT22] {msg}")
                push_dev_log("ok", msg, payload)

        except RuntimeError as err:
            msg = f"Geçici okuma hatası: {err}"
            print(f"[DHT22] {msg}")
            push_dev_log("warn", msg, {"pin": "GPIO4", "status": "RETRY", "error": str(err)})

        except Exception as err:
            push_dev_log("error", f"Kritik hata: {err}", {"pin": "GPIO4", "status": "ERROR", "error": str(err)})
            dht.exit()
            raise err

        time.sleep(READ_INTERVAL_SEC)


if __name__ == "__main__":
    main()

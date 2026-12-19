import json
import os
import time
import board
import adafruit_dht
import requests

# Sıcaklık ve nem verisinin gönderileceği yerel Rust köprüsü uç noktası
BRIDGE_URL = "http://127.0.0.1:5050/api/sensor/temperature"
STATE_FILE = "/tmp/ayna_dht22.json"
READ_INTERVAL_SEC = 5  # DHT22 datasheet gereği iki okuma arasında en az ~2 sn ister


def main():
    dht = adafruit_dht.DHT22(board.D4, use_pulseio=False)
    print("[DHT22] GPIO4 üzerinden başlatıldı...")

    retry_streak = 0
    while True:
        try:
            # Tek veri telinden gelen 40-bit çerçeveden (16 nem + 16 sıcaklık + 8 checksum) okunur
            temp, hum = dht.temperature, dht.humidity
            if temp is not None and hum is not None:
                retry_streak = 0
                payload = {
                    "status": "OK",
                    "temperature": round(float(temp), 1),
                    "humidity": round(float(hum), 1),
                    "unit": "°C",
                    "pin": "GPIO4",
                    "model": "DHT22",
                }
                # Atomik dosya yazımı: önce .tmp'ye yazıp taşıyarak yarım JSON okunmasını önler
                tmp = STATE_FILE + ".tmp"
                with open(tmp, "w", encoding="utf-8") as f:
                    json.dump(payload, f)
                os.replace(tmp, STATE_FILE)

                # Ölçümü Rust köprüsüne HTTP POST ile gönder
                try:
                    requests.post(BRIDGE_URL, json=payload, timeout=2)
                except requests.RequestException:
                    pass

                print(f"[DHT22] {payload['temperature']}°C | %{payload['humidity']} nem")

        except RuntimeError as err:
            # Linux kesmeleri darbeyi kaydırırsa checksum tutmaz; ilk 2 hatada 2.1 sn sonra tekrar dene
            retry_streak += 1
            if retry_streak < 3:
                time.sleep(2.1)
                continue
            print(f"[DHT22] Geçici okuma hatası: {err}")

        except Exception as err:
            dht.exit()
            raise err

        time.sleep(READ_INTERVAL_SEC)


if __name__ == "__main__":
    main()

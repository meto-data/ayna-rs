import json
import time
import board         # Adafruit'in Raspberry Pi pin isimlerini tanıyan kütüphanesi
import adafruit_dht  # DHT11/22 sensörleriyle haberleşen sürücü kütüphane
import requests      # Backend sunucusuna HTTP POST isteği atmak için

BRIDGE_URL = "http://127.0.0.1:5050/api/sensor/temperature"  # Yereldeki backend adresi
STATE_FILE = "/tmp/ayna_dht22.json"                          # RAM diskindeki (/tmp) geçici durum dosyası
READ_INTERVAL_SEC = 5                                        # Sensörü kaç saniyede bir okuyacağımız


def main():
    # - board.D4: GPIO4 (fiziksel Pin 7)
    # - use_pulseio=False: Linux'ta arka plan darbe yakalama (libgpiod/pulseio) yerine doğrudan Python zamanlaması kullan (aşağıda detayını açtım).
    dht = adafruit_dht.DHT22(board.D4, use_pulseio=False)
    print("[DHT22] GPIO4 üzerinden başlatıldı...")

    while True:
        try:
            temp = dht.temperature
            hum = dht.humidity

            if temp is not None and hum is not None:
                # Backend'e ve dosyaya gidecek standart veri paketi
                payload = {
                    "status": "OK",
                    "temperature": round(float(temp), 1),  # 24.367 -> 24.4 (tek ondalık)
                    "humidity": round(float(hum), 1),
                    "unit": "°C",
                    "pin": "GPIO4",
                    "model": "DHT22",
                }

                # 1) ATOMİK YEREL DOSYA YAZMA
                # Doğrudan STATE_FILE'a yazmak yerine önce ".tmp" dosyasına yazıp
                # sonra tek hamlede adını değiştiriyoruz (yarım dosya okunmasın diye).
                tmp = STATE_FILE + ".tmp"
                with open(tmp, "w", encoding="utf-8") as f:
                    json.dump(payload, f)
                import os
                os.replace(tmp, STATE_FILE)

                # 2) AYNA BACKEND'İNE GÖNDERME
                # Backend o an kapalıysa veya yavaşsa program kilitlenmesin diye
                # 2 saniye zaman aşımı (timeout) koyup ağ hatalarını yutuyoruz.
                try:
                    requests.post(BRIDGE_URL, json=payload, timeout=2)
                except requests.RequestException:
                    pass  # Backend kapalı olsa bile yerel dosya güncellendi, devam et

                print(f"[DHT22] {payload['temperature']}°C | %{payload['humidity']}")

        except RuntimeError as err:
            # DHT22'nin tek-tel protokolü mikrosaniye hassasiyetindedir.
            # Linux başka bir işe daldığında okuma bozulur ve RuntimeError atar.
            # Bu normaldir; programı çökertmeden bir sonraki turda tekrar deneriz.
            print(f"[DHT22] Geçici okuma hatası: {err}")

        except Exception as err:
            # RuntimeError dışındaki ciddi hatalarda (ör. Ctrl+C veya donanım kopması)
            # GPIO pinini temizce serbest bırak (dht.exit()) ve hatayı yukarı fırlat.
            dht.exit()
            raise err

        time.sleep(READ_INTERVAL_SEC)


# Bu dosya doğrudan çalıştırıldığında main() başlasın; başka bir dosyaya import edilirse
# otomatik çalışmasın diye standart Python koruma bloğu.
if __name__ == "__main__":
    main()

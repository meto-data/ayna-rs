from collections import deque
import time
import RPi.GPIO as GPIO
import requests

# Parlaklık komutunun gönderileceği yerel Rust köprüsü uç noktası
MIRROR_CFG_URL = "http://127.0.0.1:5050/api/config/mirror"
LDR_PIN = 17       # BCM GPIO17 = Fiziksel Pin 11 (LM393 karşılaştırıcı DO ucu)
DARK_STATE = 1     # Bu modülde 1 = karanlık, 0 = aydınlık
BRIGHT_NIGHT, BRIGHT_DAY = 50, 100
SAMPLE_WINDOW = 5 ## En son 5 örneği al; bu en sn 5 örnekten en fazla durum hangsiiyse


def set_brightness(level: int):
    # Hesaplanan parlaklık yüzdesini (50 veya 100) Rust köprüsüne HTTP POST ile iletir
    try:
        requests.post(MIRROR_CFG_URL, json={"brightness": level}, timeout=2)
        print(f"[LDR] Parlaklık -> %{level}")
    except requests.RequestException as err:
        print(f"[LDR] Köprü hatası: {err}")


def main():
    # BCM numaralandırması: 17 yazınca işlemci GPIO17 (Pin 11) seçilir
    GPIO.setmode(GPIO.BCM)
    GPIO.setup(LDR_PIN, GPIO.IN)

    # Son 5 ölçümü tutan örneklem penceresi: anlık gölgede ekranın titremesini önler
    samples = deque(maxlen=SAMPLE_WINDOW)
    current_level = None
    print(f"[LDR] GPIO{LDR_PIN} ışık takibi aktif...")

    try:
        while True:
            # Pi'de ADC olmadığı için LDR modülünün ürettiği dijital 0/1 değeri okunur
            raw = int(GPIO.input(LDR_PIN)) 
            samples.append(1 if raw == DARK_STATE else 0)

            # Çoğunluk oylaması: son 5 ölçümün en az 3'ü karanlıksa %50, yoksa %100
            if len(samples) == SAMPLE_WINDOW:
                target = BRIGHT_NIGHT if sum(samples) >= (SAMPLE_WINDOW // 2 + 1) else BRIGHT_DAY
                if target != current_level:
                    set_brightness(target)
                    current_level = target

            time.sleep(1.0)
    finally:
        # Çıkışta GPIO ayarlarını temizle
        GPIO.cleanup()


if __name__ == "__main__":
    main()

from collections import deque  # Sabit uzunluklu kuyruk (kayan pencere / sliding window için)
import time                    # Döngüde bekleme (sleep) yapmak için
import RPi.GPIO as GPIO        # Raspberry Pi GPIO pinlerini doğrudan okumak için
import requests                # Ayna backend'ine HTTP POST isteği atmak için

# Sabit ayarlar
MIRROR_CFG_URL = "http://127.0.0.1:5050/api/config/mirror"  # Parlaklık ayarının gideceği yerel API
LDR_PIN = 11          # BCM numaralandırmasına göre GPIO11 (Fiziksel Pin 23'e denk gelir)
DARK_STATE = 1        # Çoğu LM393 modülünde karanlık = 1 (HIGH), aydınlık = 0 (LOW)
BRIGHT_NIGHT = 50     # Karanlıkta ekran göz almasın diye %50 parlaklık
BRIGHT_DAY = 100      # Aydınlıkta net görünsün diye %100 parlaklık
SAMPLE_WINDOW = 5     # Karar vermeden önce son kaç ölçümü biriktireceğimiz
POLL_SEC = 2.0        # Sensörü kaç saniyede bir okuyacağımız


def set_brightness(level: int):
    try:
        # JSON gövdesiyle parlaklığı gönder; sunucu yanıt vermezse 2 sn sonra vazgeç
        requests.post(MIRROR_CFG_URL, json={"brightness": level}, timeout=2)
        print(f"[LDR] Parlaklık -> %{level}")
    except requests.RequestException as err:
        # Backend kapalıysa program çökmesin, sadece hatayı yazdırıp devam etsin
        print(f"[LDR] Köprü hatası: {err}")


def main():
    # Pin numaralarını fiziksel sıraya (BOARD) göre değil, işlemci ismine (BCM) göre kullan
    GPIO.setmode(GPIO.BCM)
    # LDR_PIN'i veri okuyacağımız için GİRİŞ (IN) pini olarak ayarla
    GPIO.setup(LDR_PIN, GPIO.IN)

    # En fazla 5 eleman tutan kuyruk. 6. eleman geldiğinde en eski 1. eleman otomatik silinir.
    samples = deque(maxlen=SAMPLE_WINDOW)

    # Son gönderilen parlaklık değerini hafızada tutar (gereksiz tekrar istek atmamak için)
    current_level = None
    print(f"[LDR] GPIO{LDR_PIN} ışık takibi aktif...")

    try:
        while True:
            # Pinden gelen voltaj DARK_STATE (1) ise karanlık (1), değilse aydınlık (0) kaydet
            is_dark = 1 if GPIO.input(LDR_PIN) == DARK_STATE else 0
            samples.append(is_dark)

            # İlk 5 ölçüm dolmadan (program yeni açıldığında) acele karar verme
            if len(samples) == SAMPLE_WINDOW:
                # Çoğunluk oylaması: 5 ölçümden en az 3'ü (5 // 2 + 1) karanlık ise gece modu
                target = BRIGHT_NIGHT if sum(samples) >= (SAMPLE_WINDOW // 2 + 1) else BRIGHT_DAY

                # Sadece parlaklık gerçekten değiştiyse backend'e istek at
                if target != current_level:
                    set_brightness(target)
                    current_level = target

            time.sleep(POLL_SEC)
    finally:
        # Program Ctrl+C veya hatayla kapansa bile mutlaka çalışır;
        # GPIO pinlerini sıfırlar ki bir sonraki çalıştırmada "pin meşgul" uyarısı vermesin.
        GPIO.cleanup()


if __name__ == "__main__":
    main()

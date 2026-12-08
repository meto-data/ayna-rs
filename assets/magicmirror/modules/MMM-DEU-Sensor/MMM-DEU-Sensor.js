/* global Module, Log */

/**
 * ==============================================================================
 * DOKUZ EYLÜL ÜNİVERSİTESİ - AKILLI AYNA (IoT) MODÜLÜ: MMM-DEU-Sensor
 * ==============================================================================
 * Proje: DEÜ Yönetim Bilişim Sistemleri (YBS) Akıllı Ayna Konsolu
 * Modül Amacı:
 *   Raspberry Pi GPIO pinlerine bağlı çevresel ısı ve nem sensörlerinden (DHT22,
 *   DS18B20 vb.) gelen oda sıcaklığı telemetrisini sol alt köşede monokrom ve
 *   estetik biçimde görüntüler. Sensör henüz takılı değilse donanım bekleme
 *   durumunu net bir biçimde bildirir.
 *
 * Akademik & Mimari İlkeler:
 *   - %100 Modüler MagicMirror² standardı.
 *   - FastAPI bridge /api/sensor/temperature uç noktasından beslenir.
 * ==============================================================================
 */

Module.register("MMM-DEU-Sensor", {
	defaults: {
		bridgeUrl: "http://127.0.0.1:5050",
		updateInterval: 10 * 1000 // 10 saniye
	},

	getStyles () {
		return ["MMM-DEU-Sensor.css"];
	},

	start () {
		Log.info(`[MMM-DEU-Sensor] Modül başlatıldı.`);
		this.authenticated = (typeof localStorage !== "undefined" && localStorage.getItem("deu_authenticated") === "true");
		this.sensorData = {
			status: "WAITING_SENSOR",
			temperature: "--",
			humidity: "--",
			unit: "°C",
			pin: "GPIO4",
			model: "DHT22 / DS18B20",
			message: "Sensör Bekleniyor"
		};
		this.loaded = false;

		// Soket hazır olduğunda veri çekmeyi dene
		setTimeout(() => {
			this.getData();
		}, 1000);

		this.timer = setInterval(() => {
			this.getData();
		}, this.config.updateInterval);
	},

	getData () {
		this.sendSocketNotification("FETCH_SENSOR_DATA", {
			bridgeUrl: this.config.bridgeUrl
		});
	},

	socketNotificationReceived (notification, payload) {
		if (notification === "SENSOR_DATA") {
			if (payload && payload.authenticated === false) {
				this.authenticated = false;
				return;
			}
			if (payload) {
				const sig = JSON.stringify(payload);
				if (this.loaded && this._lastDataSig === sig) return;
				this._lastDataSig = sig;
				this.authenticated = Boolean(payload.authenticated);
				this.sensorData = payload;
				this.loaded = true;
				this.updateDom(0);
			}
		}
	},

	notificationReceived (notification, payload, sender) {
		if (notification === "DEU_AUTH_COMPLETED" || notification === "AUTH_SUCCESS" || notification === "DEU_FORCE_REFRESH") {
			this.authenticated = true;
			this.getData();
		} else if (notification === "DEU_PAGE_CHANGED") {
			if (!this.loaded) {
				this.getData();
			}
		} else if (notification === "DEU_AUTH_LOGOUT") {
			this.authenticated = false;
			this.getData();
		}
	},

	getDom () {
		const wrapper = document.createElement("div");
		wrapper.className = "deu-sensor-box";

		const isWaiting = this.sensorData.status === "WAITING_SENSOR" || this.sensorData.status === "LOCKED" || this.sensorData.temperature === "--";
		const isTempWaiting = this.sensorData.temperature === undefined || this.sensorData.temperature === null || this.sensorData.temperature === "--";
		const isHumWaiting = this.sensorData.humidity === undefined || this.sensorData.humidity === null || this.sensorData.humidity === "--";
		const tempDisplay = isTempWaiting ? "-- °C" : `${this.sensorData.temperature}${this.sensorData.unit || "°C"}`;
		const humDisplay = isHumWaiting ? "% --" : `%${this.sensorData.humidity}`;
		const subHtml = isWaiting
			? `<span><i class="fa fa-microchip" style="margin-right: 4px; opacity: 0.7;"></i>DHT22 • Hazır (Standby)</span>`
			: `<span><i class="fa fa-wifi" style="margin-right: 4px;"></i>Canlı Telemetri • ${this.sensorData.pin || "GPIO4"}</span>`;

		wrapper.innerHTML = `
			<div class="deu-sensor-header dimmed xsmall">
				<i class="fa fa-temperature-half deu-sensor-icon"></i>
				<span>ODA SICAKLIĞI & NEM</span>
			</div>
			<div class="deu-sensor-main">
				<span class="deu-sensor-temp bright">${tempDisplay}</span>
				<span class="deu-sensor-sep dimmed">·</span>
				<span class="deu-sensor-hum bright">${humDisplay}</span>
			</div>
			<div class="deu-sensor-sub dimmed xsmall">
				${subHtml}
			</div>
		`;

		return wrapper;
	}
});

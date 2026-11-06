/* global NodeHelper, require */

/**
 * ==============================================================================
 * DOKUZ EYLÜL ÜNİVERSİTESİ - AKILLI AYNA: MMM-DEU-Schedule / node_helper.js
 * ==============================================================================
 * Modül Amacı:
 *   DEÜ DEBİS sisteminden haftalık ders programını yerel köprü sunucusu (FastAPI)
 *   üzerinden asenkron olarak çeken, IPC soketi üzerinden ön yüz modülüne (frontend)
 *   aktaran arka plan yardımcı işlemcisi (Node.js runtime).
 * 
 * Mimari Avantaj:
 *   Tüm ağ istekleri ve JSON ayrıştırma işlemleri Node.js arka plan iş parçacığında
 *   (worker thread) çalışır. Bu sayede ayna ön yüzündeki animasyonlar, saat tikleri
 *   ve hava durumu grafikleri ASLA donmaz veya gecikme (jank) yaşamaz.
 * ==============================================================================
 */

const NodeHelper = require("node_helper");
const http = require("http");

module.exports = NodeHelper.create({

	start () {
		console.log("[MMM-DEU-Schedule] Node Helper arka plan servisi başlatıldı.");
		this.fetchTimer = null;
		this.config = { bridgeUrl: "http://127.0.0.1:5050", updateInterval: 120000 };
	},

	/**
	 * Ön yüz (browser) modülünden gelen soket bildirimlerini dinler.
	 */
	socketNotificationReceived (notification, payload) {
		if (notification === "CONFIG") {
			this.config = payload || this.config;
			this.fetchSchedule();

			// Belirlenen periyotta (varsayılan: 30 dk) otomatik güncelle
			if (!this.fetchTimer) {
				const interval = (this.config && this.config.updateInterval) || 120000; // 2 dakika
				this.fetchTimer = setInterval(() => {
					this.fetchSchedule();
				}, interval);
			}
		} else if (notification === "REFRESH_SCHEDULE") {
			this.fetchSchedule();
		}
	},

	/**
	 * Köprü sunucusundan (FastAPI / 5050) ders programı JSON verisini çeker.
	 */
	fetchSchedule () {
		const bridgeUrl = (this.config && this.config.bridgeUrl) || "http://127.0.0.1:5050";
		const endpoint = `${bridgeUrl}/api/debis/schedule`;

		http.get(endpoint, (res) => {
			let data = "";
			res.on("data", (chunk) => {
				data += chunk;
			});

			res.on("end", () => {
				try {
					const json = JSON.parse(data);
					if (json && json.days) {
						this.sendSocketNotification("DEU_SCHEDULE_DATA", json);
					} else {
						console.warn("[MMM-DEU-Schedule] Sunucudan boş ders programı döndü.");
					}
				} catch (err) {
					console.error("[MMM-DEU-Schedule] JSON parse hatası:", err.message);
				}
			});
		}).on("error", (err) => {
			console.error("[MMM-DEU-Schedule] Köprü sunucusuna erişilemedi:", err.message);
		});
	}
});

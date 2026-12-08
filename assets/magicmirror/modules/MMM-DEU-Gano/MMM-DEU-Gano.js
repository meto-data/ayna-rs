/* global Module, Log */

/**
 * ==============================================================================
 * DOKUZ EYLÜL ÜNİVERSİTESİ - AKILLI AYNA (IoT) MODÜLÜ: MMM-DEU-Gano
 * ==============================================================================
 * Proje: DEÜ Yönetim Bilişim Sistemleri (YBS) Akıllı Ayna Konsolu
 * Modül Amacı:
 *   1. Sayfada (Günlük Bakış) sağ alt köşede minimal, şık ve monokrom bir
 *   biçimde DEBİS resmi transkript verisini (GANO ve tamamlanan AKTS) gösterir.
 *   Sol alt köşedeki oda sıcaklığı sensörü ile tam simetrik bir HUD dengesi kurar.
 *
 * Akademik & Mimari İlkeler:
 *   - %100 Modüler MagicMirror² standardı.
 *   - FastAPI bridge /api/debis/academic uç noktasından beslenir.
 *   - Sıfır mock/sahte veri: Doğrudan DEBİS oturumundan çekilen GNO değerini yansıtır.
 * ==============================================================================
 */

Module.register("MMM-DEU-Gano", {
	defaults: {
		bridgeUrl: "http://127.0.0.1:5050",
		updateInterval: 120 * 1000 // 2 dakikada bir güncelle
	},

	getStyles () {
		return ["MMM-DEU-Gano.css"];
	},

	start () {
		Log.info(`[MMM-DEU-Gano] Modül başlatıldı.`);
		this.authenticated = (typeof localStorage !== "undefined" && localStorage.getItem("deu_authenticated") === "true");
		this.academicData = null;
		this.loaded = false;

		// Soket hazır olduğunda veri çekmeyi dene
		setTimeout(() => {
			this.getData();
		}, 1000);

		this.timer = setInterval(() => {
			if (this.authenticated) {
				this.getData();
			}
		}, this.config.updateInterval);
	},

	getData () {
		this.sendSocketNotification("FETCH_ACADEMIC_DATA", {
			bridgeUrl: this.config.bridgeUrl
		});
	},

	socketNotificationReceived (notification, payload) {
		if (notification === "ACADEMIC_DATA") {
			if (payload && payload.authenticated === false) {
				if (!this.authenticated && !this.loaded && this.academicData === null) return;
				this.authenticated = false;
				this.academicData = null;
				this.loaded = false;
				this._lastDataSig = null;
				this.updateDom(0);
				return;
			}
			if (payload && (payload.success || payload.student_name)) {
				const sig = JSON.stringify(payload);
				if (this.loaded && this._lastDataSig === sig) return;
				this._lastDataSig = sig;
				this.authenticated = true;
				this.academicData = payload;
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
			if (this.authenticated && (!this.loaded || !this.academicData)) {
				this.getData();
			}
		} else if (notification === "DEU_AUTH_LOGOUT") {
			this.authenticated = false;
			this.academicData = null;
			this.loaded = false;
			this._lastDataSig = null;
			this.updateDom(0);
		}
	},

	getDom () {
		const wrapper = document.createElement("div");
		wrapper.className = "deu-gano-box";

		if (!this.authenticated || !this.loaded || !this.academicData) {
			wrapper.style.display = "none";
			return wrapper;
		}

		const gnoVal = this.academicData.gno ? Number(this.academicData.gno).toFixed(2) : "--";
		const aktsVal = this.academicData.akts ? this.academicData.akts : "--";

		wrapper.innerHTML = `
			<div class="deu-gano-header dimmed xsmall">
				<i class="fa fa-graduation-cap deu-gano-icon"></i>
				<span>AKADEMİK GANO</span>
			</div>
			<div class="deu-gano-main">
				<span class="deu-gano-prefix dimmed">GANO:</span>
				<span class="deu-gano-val bright">${gnoVal}</span>
			</div>
			<div class="deu-gano-sub dimmed xsmall">
				<span>${aktsVal} AKTS • DEBİS</span>
			</div>
		`;

		return wrapper;
	}
});

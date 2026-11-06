/* global Module, Log */

/**
 * ==============================================================================
 * DOKUZ EYLÜL ÜNİVERSİTESİ - AKILLI AYNA: MMM-DEU-Commute
 * ==============================================================================
 * ESHOT, İZBAN, Yürüyüş güzergâhları ile DEBİS ders programını ve saatlik hava
 * durumunu harmanlayan akıllı ulaşım ve yağmur erken uyarı modülü.
 *
 * İlkeler:
 * - Kesinlikle emoji içermez; tüm simgeler standart FontAwesome ikonlarıdır.
 * - Monokrom, yüksek kontrastlı HUD estetiği.
 * - Emir verici olmayan, nesnel ve zarif durum bilgilendirmesi.
 * - "Aldatıcı Güneş" ve "Evden Çıkış Sayacı" bildirimleri.
 * ==============================================================================
 */

Module.register("MMM-DEU-Commute", {
	defaults: {
		bridgeUrl: "http://127.0.0.1:5050",
		updateInterval: 120 * 1000, // 2 dakika (120 saniye)
		animationSpeed: 400,
		showOnlyWhenActive: false // Eğer aktif uyarı/sayaç yoksa sade bir rota satırı göster
	},

	getStyles () {
		return ["MMM-DEU-Commute.css"];
	},

	start () {
		Log.info("[MMM-DEU-Commute] Modül başlatıldı.");
		this.authenticated = (typeof localStorage !== "undefined" && localStorage.getItem("deu_authenticated") === "true");
		this.commuteData = null;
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
		this.sendSocketNotification("FETCH_COMMUTE_STATUS", {
			bridgeUrl: this.config.bridgeUrl
		});
	},

	socketNotificationReceived (notification, payload) {
		if (notification === "COMMUTE_STATUS_DATA") {
			if (payload && payload.authenticated === false) {
				this.authenticated = false;
				this.loaded = false;
				this.commuteData = null;
				this.updateDom(0);
				return;
			}
			if (payload && payload.success) {
				this.authenticated = true;
				this.commuteData = payload;
				this.loaded = true;
				this.updateDom(0);
			}
		}
	},

	notificationReceived (notification, payload, sender) {
		if (notification === "DEU_AUTH_COMPLETED" || notification === "AUTH_SUCCESS" || notification === "DEU_SESSION_UPDATED" || notification === "COMMUTE_UPDATED" || notification === "DEU_FORCE_REFRESH") {
			this.authenticated = true;
			this.getData();
		} else if (notification === "DEU_PAGE_CHANGED") {
			if (this.authenticated && (!this.loaded || !this.commuteData)) {
				this.getData();
			}
		} else if (notification === "DEU_AUTH_LOGOUT") {
			this.authenticated = false;
			this.loaded = false;
			this.commuteData = null;
			this.updateDom(0);
		}
	},

	getDom () {
		const wrapper = document.createElement("div");
		wrapper.className = "deu-commute-wrapper";

		if (!this.authenticated || !this.loaded || !this.commuteData) {
			wrapper.style.display = "none";
			return wrapper;
		}

		const data = this.commuteData;

		// ----------------------------------------------------------------------
		// 0. ÜST BİLDİRİM VE DURUM BAŞLIĞI (Tüm sayfalarda görünen global bildirim rozeti)
		// ----------------------------------------------------------------------
		const badge = data.notification_badge || {
			alert_level: "normal",
			pulse: false,
			alert_text: "SİSTEM GÜNCEL"
		};
		const alertLevel = badge.alert_level || "normal";
		const isPulsing = badge.pulse ? "pulse" : "";
		const alertText = badge.alert_text || "SİSTEM GÜNCEL";

		const topBar = document.createElement("div");
		topBar.className = "deu-sk-top-bar";
		topBar.innerHTML = `
			<div class="deu-sk-top-title dimmed xsmall">DOKUZ EYLÜL ÜNİVERSİTESİ • YBS</div>
			<div class="deu-sk-bell-container ${alertLevel} ${isPulsing}">
				${alertText ? `<span class="deu-sk-bell-text">${alertText}</span>` : ""}
				<i class="fa fa-bell deu-sk-bell-icon"></i>
			</div>
		`;
		wrapper.appendChild(topBar);

		const hasRain = Boolean(data.has_rain);

		const line = document.createElement("div");
		line.className = "deu-weather-status-line";

		if (hasRain) {
			line.innerHTML = `
				<i class="fa fa-umbrella deu-weather-icon bright" style="margin-right: 6px;"></i>
				<span class="bright small">${data.summary}</span>
				<span class="dimmed xsmall" style="margin-left: 8px;">• ${data.city || "İzmir"} ${data.temperature}°C</span>
			`;
		} else {
			const iconClass = data.icon || "fa-sun-o";
			line.innerHTML = `
				<i class="fa ${iconClass} deu-weather-icon dimmed" style="margin-right: 6px;"></i>
				<span class="dimmed xsmall">${data.summary} • ${data.city || "İzmir"} ${data.temperature}°C (${data.weather_desc})</span>
			`;
		}

		wrapper.appendChild(line);
		return wrapper;
	}
});

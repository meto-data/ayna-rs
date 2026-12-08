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
				if (!this.authenticated && !this.loaded && this.commuteData === null) return;
				this.authenticated = false;
				this.loaded = false;
				this.commuteData = null;
				this._lastDataSig = null;
				this.updateDom(0);
				return;
			}
			if (payload && payload.success) {
				const sig = JSON.stringify(payload);
				if (this.loaded && this._lastDataSig === sig) return;
				this._lastDataSig = sig;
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
		} else if (notification === "DEU_HEALTH_SYNC") {
			const issues = (payload && Array.isArray(payload.issues)) ? payload.issues : [];
			const hSig = JSON.stringify(issues.map((i) => `${i.id}:${i.status}`));
			if (this._lastHealthSig !== hSig) {
				this._lastHealthSig = hSig;
				this.healthIssues = issues;
				if (this.authenticated && this.loaded) this.updateDom(0);
			}
		} else if (notification === "DEU_AUTH_LOGOUT") {
			this.authenticated = false;
			this.loaded = false;
			this.commuteData = null;
			this.healthIssues = [];
			this._lastDataSig = null;
			this._lastHealthSig = null;
			this.updateDom(0);
		}
	},

	esc (v) {
		return String(v == null ? "" : v)
			.replace(/&/g, "&amp;")
			.replace(/</g, "&lt;")
			.replace(/>/g, "&gt;")
			.replace(/"/g, "&quot;")
			.replace(/'/g, "&#39;");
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
		const alertLevel = this.esc(badge.alert_level || "normal");
		const isPulsing = badge.pulse ? "pulse" : "";
		const alertText = this.esc(badge.alert_text || "SİSTEM GÜNCEL");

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
		const tempVal = data.temperature === null || data.temperature === undefined ? "--" : this.esc(data.temperature);
		const cityVal = this.esc(data.city || "İzmir");
		const summaryVal = this.esc(data.summary || "");
		const descVal = this.esc(data.weather_desc || "");

		const line = document.createElement("div");
		line.className = "deu-weather-status-line";

		if (hasRain) {
			line.innerHTML = `
				<i class="fa fa-umbrella deu-weather-icon bright" style="margin-right: 6px;"></i>
				<span class="bright small">${summaryVal}</span>
				<span class="dimmed xsmall" style="margin-left: 8px;">• ${cityVal} ${tempVal}°C</span>
			`;
		} else {
			const iconClass = this.esc(data.icon || "fa-sun-o");
			line.innerHTML = `
				<i class="fa ${iconClass} deu-weather-icon dimmed" style="margin-right: 6px;"></i>
				<span class="dimmed xsmall">${summaryVal} • ${cityVal} ${tempVal}°C (${descVal})</span>
			`;
		}

		wrapper.appendChild(line);

		// Koşullu veri kaynağı uyarısı: her şey sağlamsa 0px (hiç çizilmez)
		const issues = Array.isArray(this.healthIssues) ? this.healthIssues : [];
		if (issues.length > 0) {
			const hasHardDown = issues.some((i) => i.status === "DOWN" || i.status === "AUTH_EXPIRED");
			const names = issues.slice(0, 3).map((i) => this.esc(i.short_name || i.id)).join(", ");
			const extra = issues.length > 3 ? ` +${issues.length - 3}` : "";
			const warnLine = document.createElement("div");
			warnLine.className = "deu-health-alert-pill xsmall";
			warnLine.style.cssText = `margin-top:4px;font-size:0.62rem;letter-spacing:0.6px;color:${hasHardDown ? "#fca5a5" : "#fcd34d"};`;
			warnLine.innerHTML = `<i class="fa fa-triangle-exclamation" style="margin-right:5px;"></i>${issues.length === 1 ? `${names} ${issues[0].status === "AUTH_EXPIRED" ? "OTURUM DÜŞTÜ" : (issues[0].status === "DOWN" ? "KAPALI" : "YAVAŞ/ÖNBELLEK")}` : `${issues.length} KAYNAK SORUNLU (${names}${extra})`}`;
			wrapper.appendChild(warnLine);
		}
		return wrapper;
	}
});

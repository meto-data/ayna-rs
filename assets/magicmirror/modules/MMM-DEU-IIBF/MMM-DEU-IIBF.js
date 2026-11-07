/* global Module, Log */

/**
 * ==============================================================================
 * DOKUZ EYLÜL ÜNİVERSİTESİ - AKILLI AYNA (IoT) MODÜLÜ: MMM-DEU-IIBF
 * ==============================================================================
 * Proje: DEÜ Yönetim Bilişim Sistemleri (YBS) Akıllı Ayna Konsolu
 * Modül Amacı:
 *   DEÜ İİBF (İktisadi ve İdari Bilimler Fakültesi) web sitesinden son flaş haberleri
 *   ve öğrenci işleri duyurularını çekerek sol kolonda (yemekhane menüsünün altında)
 *   yüksek kontrastlı, temiz ve şık bir liste halinde sunar.
 * ==============================================================================
 */

Module.register("MMM-DEU-IIBF", {
	defaults: {
		bridgeUrl: "http://127.0.0.1:5050",
		updateInterval: 2 * 60 * 1000, // 2 dakika (120 saniye)
		maxItems: 5
	},

	getStyles () {
		return ["MMM-DEU-IIBF.css"];
	},

	start () {
		Log.info(`[MMM-DEU-IIBF] Modül başlatıldı.`);
		this.authenticated = (typeof localStorage !== "undefined" && localStorage.getItem("deu_authenticated") === "true");
		this.newsItems = [];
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
		this.sendSocketNotification("FETCH_IIBF_NEWS", {
			bridgeUrl: this.config.bridgeUrl,
			limit: this.config.maxItems
		});
	},

	socketNotificationReceived (notification, payload) {
		if (notification === "IIBF_NEWS_DATA") {
			if (payload && payload.authenticated === false) {
				this.authenticated = false;
				this.loaded = false;
				this.newsItems = [];
				this.updateDom(0);
				return;
			}
			if (payload && payload.success) {
				this.authenticated = true;
				this.newsItems = payload.items || [];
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
			if (this.authenticated && (!this.loaded || this.newsItems.length === 0)) {
				this.getData();
			}
		} else if (notification === "DEU_AUTH_LOGOUT") {
			this.authenticated = false;
			this.loaded = false;
			this.newsItems = [];
			this.updateDom(0);
		}
	},

	getDom () {
		const wrapper = document.createElement("div");
		wrapper.className = "deu-iibf-container";

		if (!this.authenticated) {
			wrapper.style.display = "none";
			return wrapper;
		}

		if (!this.loaded) {
			wrapper.innerHTML = `<div class="deu-iibf-loading"><div class="deu-shimmer"><div class="deu-shimmer-line" style="width:88%"></div><div class="deu-shimmer-line" style="width:62%"></div><div class="deu-shimmer-line" style="width:44%"></div></div></div>`;
			return wrapper;
		}

		if (this.newsItems.length === 0) {
			wrapper.innerHTML = `<div class="deu-iibf-empty dimmed xsmall">Güncel fakülte duyurusu bulunamadı.</div>`;
			return wrapper;
		}

		const header = document.createElement("div");
		header.className = "deu-iibf-header";
		header.innerHTML = `
			<i class="fa fa-newspaper deu-iibf-header-icon"></i>
			<span>İİBF & ÖĞRENCİ İŞLERİ DUYURULARI</span>
		`;
		wrapper.appendChild(header);

		const list = document.createElement("div");
		list.className = "deu-iibf-list";

		this.newsItems.slice(0, this.config.maxItems).forEach((item) => {
			const row = document.createElement("div");
			row.className = "deu-iibf-item";
			const isRecent = Boolean(item.is_recent);
			const titleClass = isRecent ? "bright" : "dimmed";

			row.innerHTML = `
				<div class="deu-iibf-meta">
					<span class="deu-iibf-tag">[${item.kategori || "Duyuru"}]</span>
					<span class="deu-iibf-date">${item.tarih || ""}</span>
				</div>
				<div class="deu-iibf-title ${titleClass}">${item.baslik}</div>
			`;
			list.appendChild(row);
		});

		wrapper.appendChild(list);
		return wrapper;
	}
});

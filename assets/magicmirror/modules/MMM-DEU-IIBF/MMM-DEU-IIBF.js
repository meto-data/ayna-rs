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
		this.newsTitle = "İİBF & DEÜ DUYURULARI";
		this.disabledByFilter = false;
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
				if (!this.authenticated && !this.loaded && this.newsItems.length === 0) return;
				this.authenticated = false;
				this.loaded = false;
				this.newsItems = [];
				this.newsTitle = "DEÜ DUYURULARI";
				this.disabledByFilter = false;
				this._lastDataSig = null;
				this.updateDom(0);
				return;
			}
			if (payload && payload.success) {
				const sig = JSON.stringify(payload);
				if (this.loaded && this._lastDataSig === sig) return;
				this._lastDataSig = sig;
				this.authenticated = true;
				const items = Array.isArray(payload.items) ? [...payload.items] : [];
				items.sort((a, b) => this.parseTrDateMs(b && b.tarih) - this.parseTrDateMs(a && a.tarih));
				this.newsItems = items;
				this.newsTitle = payload.title || "İİBF & DEÜ DUYURULARI";
				this.disabledByFilter = Boolean(payload.disabled_by_filter);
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
			if (this.authenticated && !this.loaded) {
				this.getData();
			}
		} else if (notification === "DEU_AUTH_LOGOUT") {
			this.authenticated = false;
			this.loaded = false;
			this.newsItems = [];
			this.newsTitle = "DEÜ DUYURULARI";
			this._lastDataSig = null;
			this.updateDom(0);
		}
	},

	decodeEntities (s) {
		let str = String(s == null ? "" : s);
		for (let i = 0; i < 3; i++) {
			str = str
				.replace(/&amp;/gi, "&")
				.replace(/&#0*(\d+);/g, (_, dec) => String.fromCharCode(parseInt(dec, 10)))
				.replace(/&#x0*([0-9a-fA-F]+);/gi, (_, hex) => String.fromCharCode(parseInt(hex, 16)))
				.replace(/&apos;/gi, "'")
				.replace(/&quot;/gi, '"')
				.replace(/&nbsp;/gi, " ");
		}
		return str
			.replace(/&/g, "&amp;")
			.replace(/</g, "&lt;")
			.replace(/>/g, "&gt;")
			.replace(/"/g, "&quot;")
			.replace(/'/g, "&#39;");
	},

	parseTrDateMs (s) {
		if (!s) return 0;
		const str = this.decodeEntities(s).trim();
		let m = str.match(/^(\d{1,2})[./-](\d{1,2})[./-](\d{4})/);
		if (m) {
			return new Date(parseInt(m[3], 10), parseInt(m[2], 10) - 1, parseInt(m[1], 10)).getTime() || 0;
		}
		m = str.match(/^(\d{4})-(\d{1,2})-(\d{1,2})/);
		if (m) {
			return new Date(parseInt(m[1], 10), parseInt(m[2], 10) - 1, parseInt(m[3], 10)).getTime() || 0;
		}
		const months = {
			oca: 0, ocak: 0, "şub": 1, "şubat": 1, mar: 2, mart: 2,
			nis: 3, nisan: 3, may: 4, "mayıs": 4, haz: 5, haziran: 5,
			tem: 6, temmuz: 6, "ağu": 7, "ağustos": 7, eyl: 8, "eylül": 8,
			eki: 9, ekim: 9, kas: 10, "kasım": 10, ara: 11, "aralık": 11
		};
		const parts = str.split(/\s+/);
		if (parts.length >= 3) {
			const day = parseInt(parts[0], 10);
			const mon = months[parts[1].toLocaleLowerCase("tr-TR")];
			const year = parseInt(parts[2], 10);
			if (!isNaN(day) && mon !== undefined && !isNaN(year)) {
				return new Date(year, mon, day).getTime() || 0;
			}
		}
		const parsed = Date.parse(str);
		return isNaN(parsed) ? 0 : parsed;
	},

	isWithin7Days (s) {
		const ms = this.parseTrDateMs(s);
		if (!ms) return false;
		const diffDays = (Date.now() - ms) / (1000 * 60 * 60 * 24);
		return diffDays >= -1 && diffDays <= 7.5;
	},

	getDom () {
		const wrapper = document.createElement("div");
		wrapper.className = "deu-iibf-container";

		if (!this.authenticated || this.disabledByFilter) {
			wrapper.style.display = "none";
			return wrapper;
		}

		if (!this.loaded) {
			wrapper.innerHTML = `<div class="deu-iibf-loading"><div class="deu-shimmer"><div class="deu-shimmer-line" style="width:88%"></div><div class="deu-shimmer-line" style="width:62%"></div><div class="deu-shimmer-line" style="width:44%"></div></div></div>`;
			return wrapper;
		}

		if (this.newsItems.length === 0) {
			wrapper.innerHTML = `<div class="deu-iibf-empty dimmed xsmall">Güncel duyuru bulunamadı.</div>`;
			return wrapper;
		}

		const header = document.createElement("div");
		header.className = "deu-iibf-header";
		header.innerHTML = `
			<i class="fa fa-newspaper deu-iibf-header-icon"></i>
			<span>${this.decodeEntities(this.newsTitle || "DEÜ DUYURULARI")}</span>
		`;
		wrapper.appendChild(header);

		const list = document.createElement("div");
		list.className = "deu-iibf-list";

		this.newsItems.slice(0, this.config.maxItems).forEach((item) => {
			const row = document.createElement("div");
			row.className = "deu-iibf-item";
			const isRecent = Boolean(item.is_recent) || this.isWithin7Days(item.tarih);
			const titleClass = isRecent ? "bright" : "dimmed";

			row.innerHTML = `
				<div class="deu-iibf-meta">
					<span class="deu-iibf-tag">[${this.decodeEntities(item.kategori || "Duyuru")}]</span>
					<span class="deu-iibf-date">${this.decodeEntities(item.tarih || "")}</span>
				</div>
				<div class="deu-iibf-title ${titleClass}">${this.decodeEntities(item.baslik)}</div>
			`;
			list.appendChild(row);
		});

		wrapper.appendChild(list);
		return wrapper;
	}
});

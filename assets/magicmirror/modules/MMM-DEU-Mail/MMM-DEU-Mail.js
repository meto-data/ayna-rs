/* global Module, Log */

/**
 * ==============================================================================
 * DEÜ Akıllı Ayna modülü: MMM-DEU-Mail (İİBF kolonu stili)
 * ogrmail (Roundcube) gelen kutusundan son postaları gösterir; İİBF
 * duyuru kartının hemen altında, onunla aynı kompakt dilde durur.
 * Gövde asla gösterilmez; yalnız gönderen + konu + kısa tarih.
 * Veri köprüden Socket.IO ile akar (FETCH_MAIL_DATA → MAIL_DATA).
 * ==============================================================================
 */
Module.register("MMM-DEU-Mail", {
	defaults: {
		updateInterval: 20 * 1000,
		maxMails: 3,
		showUnreadBadge: true
	},

	start () {
		this.data_ = null;
		this.loaded = false;
		this._lastDataSig = null;
		Log.info("[MMM-DEU-Mail] başlatıldı");
		setTimeout(() => {
			this.fetchData();
		}, 800);
		this.timer = setInterval(() => {
			this.fetchData();
		}, this.config.updateInterval);
	},

	getStyles () {
		return ["MMM-DEU-Mail.css"];
	},

	notificationReceived (notification, payload) {
		if (notification === "DEU_AUTH_COMPLETED" || notification === "AUTH_SUCCESS" || notification === "DEU_FORCE_REFRESH") {
			this.fetchData();
		} else if (notification === "DEU_AUTH_LOGOUT") {
			this.loaded = false;
			this.data_ = null;
			this._lastDataSig = null;
			this.updateDom(0);
		} else if (notification === "DEU_PAGE_CHANGED" && payload && payload.pageId === "dashboard") {
			if (!this.loaded || !this.data_) {
				this.fetchData();
			}
		}
	},

	socketNotificationReceived (notification, payload) {
		if (notification !== "MAIL_DATA") return;
		const nextData = payload || {};
		const sig = JSON.stringify(nextData);
		if (this.loaded && this._lastDataSig === sig) return;
		this._lastDataSig = sig;
		this.data_ = nextData;
		this.loaded = true;
		this.updateDom(0);
	},

	fetchData () {
		this.sendSocketNotification("FETCH_MAIL_DATA", { maxItems: this.config.maxMails });
	},

	cleanText (s) {
		let str = String(s == null ? "" : s);
		for (let i = 0; i < 4; i++) {
			str = str
				.replace(/&#0*39;/g, "'")
				.replace(/&#0*34;/g, '"')
				.replace(/&#0*(\d+);/g, (_, dec) => String.fromCharCode(parseInt(dec, 10)))
				.replace(/&#x0*([0-9a-fA-F]+);/gi, (_, hex) => String.fromCharCode(parseInt(hex, 16)))
				.replace(/&apos;/gi, "'")
				.replace(/&quot;/gi, '"')
				.replace(/&nbsp;/gi, " ")
				.replace(/&amp;/gi, "&");
		}
		return str;
	},

	getDom () {
		const wrapper = document.createElement("div");
		wrapper.className = "deu-mail-container deu-sk-section";
		const d = this.data_ || {};
		if (!d.success || !d.mails) {
			wrapper.style.display = "none";
			return wrapper;
		}

		const mails = (d.mails || []).slice(0, this.config.maxMails);

		const header = document.createElement("div");
		header.className = "deu-sk-header";
		header.innerHTML = `
			<span><i class="fa fa-envelope deu-sk-icon-accent"></i> SON E-POSTALAR</span>
			<span class="deu-sk-count">${mails.length} E-POSTA</span>
		`;
		wrapper.appendChild(header);

		const list = document.createElement("div");
		list.className = "deu-sk-list";

		if (mails.length === 0) {
			list.innerHTML = '<div class="deu-sk-empty"><i class="fa fa-inbox" style="margin-right: 6px;"></i>Gelen kutusunda e-posta bulunmuyor.</div>';
		} else {
			mails.forEach((m) => {
				const item = document.createElement("div");
				item.className = "deu-sk-item deu-sk-cal-item";

				const left = document.createElement("div");
				left.className = "deu-sk-left";
				const title = document.createElement("span");
				title.className = "deu-sk-title bright small";
				title.textContent = this.cleanText(m.subject);
				const course = document.createElement("span");
				course.className = "deu-sk-course dimmed xsmall";
				course.textContent = this.cleanText(m.from_name || m.from_email);
				left.appendChild(title);
				left.appendChild(course);

				const right = document.createElement("div");
				right.className = "deu-sk-right";
				const time = document.createElement("span");
				time.className = "deu-sk-time bright xsmall";
				time.textContent = this.cleanText(m.date);
				right.appendChild(time);

				item.appendChild(left);
				item.appendChild(right);
				list.appendChild(item);
			});
		}

		wrapper.appendChild(list);
		return wrapper;
	}
});

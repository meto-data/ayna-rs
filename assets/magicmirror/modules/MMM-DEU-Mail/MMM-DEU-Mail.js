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
		maxMails: 3,
		showUnreadBadge: true
	},

	start () {
		this.data_ = null;
		Log.info("[MMM-DEU-Mail] başlatıldı");
	},

	getStyles () {
		return ["MMM-DEU-Mail.css"];
	},

	notificationReceived (notification, payload) {
		if (notification === "DEU_AUTH_COMPLETED" || notification === "AUTH_SUCCESS" || notification === "DEU_AUTH_LOGOUT") {
			this.fetchData();
		} else if (notification === "DEU_FORCE_REFRESH") {
			this.fetchData();
		} else if (notification === "DEU_PAGE_CHANGED" && payload && payload.pageId === "dashboard") {
			this.fetchData();
		}
	},

	socketNotificationReceived (notification, payload) {
		if (notification !== "MAIL_DATA") return;
		this.data_ = payload || {};
		this.updateDom(300);
	},

	fetchData () {
		this.sendSocketNotification("FETCH_MAIL_DATA", { maxItems: this.config.maxMails });
	},

	esc (s) {
		return String(s == null ? "" : s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
	},

	getDom () {
		const wrapper = document.createElement("div");
		wrapper.className = "deu-mail-container";
		const d = this.data_ || {};
		if (!d.success || !d.mails || !d.mails.length) {
			wrapper.style.display = "none";
			return wrapper;
		}
		const unread = Number(d.unread_count || 0);
		// Kompakt rozet: "(15)" — okunmamış sayısı parantez içinde.
		const badge = this.config.showUnreadBadge && unread > 0
			? `<span class="deu-mail-count">(${unread})</span>`
			: "";
		const rows = d.mails.map((m) => `
			<div class="deu-mail-item">
				<div class="deu-mail-title${m.is_new ? " bright" : " dimmed"}" title="${this.esc(m.subject)}">${this.esc(m.subject)}</div>
				<div class="deu-mail-meta">
					<span class="deu-mail-from">${this.esc(m.from_name || m.from_email)}</span>
					<span class="deu-mail-date">&bull; ${this.esc(m.date)}</span>
				</div>
			</div>`).join("");
		wrapper.innerHTML = `
			<div class="deu-mail-header">
				<i class="fa-solid fa-envelope deu-mail-header-icon"></i>
				<span>SON E-POSTALAR</span>
				${badge}
			</div>
			<div class="deu-mail-list">${rows}</div>
		`;
		return wrapper;
	}
});

/* global Module, Log */

/**
 * ==============================================================================
 * DEÜ Akıllı Ayna modülü: MMM-DEU-Mail
 * ogrmail (Roundcube) gelen kutusundan son postaları gösterir.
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
		this.authenticated = false;
		Log.info("[MMM-DEU-Mail] başlatıldı");
	},

	getStyles () {
		return ["MMM-DEU-Mail.css"];
	},

	notificationReceived (notification, payload) {
		if (notification === "DEU_AUTH_COMPLETED" || notification === "AUTH_SUCCESS" || notification === "DEU_AUTH_LOGOUT") {
			this.authenticated = notification !== "DEU_AUTH_LOGOUT";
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
		wrapper.className = "deu-mail";
		const d = this.data_ || {};
		if (!d.success || !d.mails || !d.mails.length) {
			wrapper.style.display = "none";
			return wrapper;
		}
		const unread = Number(d.unread_count || 0);
		const rows = d.mails.map((m) => `
			<div class="deu-mail-row">
				<span class="deu-mail-dot${m.is_new ? " active" : ""}"></span>
				<div class="deu-mail-body">
					<div class="deu-mail-subject" title="${this.esc(m.subject)}">${this.esc(m.subject)}</div>
					<div class="deu-mail-from">${this.esc(m.from_name || m.from_email)} &bull; ${this.esc(m.date)}</div>
				</div>
			</div>`).join("");
		const unreadSuffix = this.config.showUnreadBadge && unread > 0 ? ` (${unread} OKUNMAMIS)` : "";
		wrapper.innerHTML = `
			<div class="deu-mail-header">
				<i class="fa-solid fa-envelope deu-mail-icon"></i>
				<span>SON E-POSTALAR${unreadSuffix}</span>
			</div>
			<div class="deu-mail-list">${rows}</div>
		`;
		return wrapper;
	}
});

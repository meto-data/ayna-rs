/* global Module, Log */

/**
 * ==============================================================================
 * DOKUZ EYLÜL ÜNİVERSİTESİ - AKILLI AYNA (IoT) MODÜLÜ: MMM-DEU-Messages
 * ==============================================================================
 * Proje: DEÜ Yönetim Bilişim Sistemleri (YBS) Akıllı Ayna Konsolu
 * Modül Amacı:
 *   2. Sayfada (Ders Programı & Duyurular) Sakai LMS eğitmen duyuru ve mesajlarını,
 *   kullanıcının isteği doğrultusunda sıcak amber/turuncu vurgu renkleriyle,
 *   şık kartlar halinde sunar.
 * ==============================================================================
 */

Module.register("MMM-DEU-Messages", {
	defaults: {
		bridgeUrl: "http://127.0.0.1:5050",
		updateInterval: 120 * 1000, // 2 dakikada bir yenile
		maxMessages: 4
	},

	getStyles () {
		return ["MMM-DEU-Messages.css"];
	},

	start () {
		Log.info("[MMM-DEU-Messages] Modül başlatıldı.");
		this.authenticated = (typeof localStorage !== "undefined" && localStorage.getItem("deu_authenticated") === "true");
		this.messages = [];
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
		this.sendSocketNotification("FETCH_MESSAGES_DATA", {
			bridgeUrl: this.config.bridgeUrl
		});
	},

	socketNotificationReceived (notification, payload) {
		if (notification === "MESSAGES_DATA") {
			if (payload && payload.authenticated === false) {
				this.authenticated = false;
				this.loaded = false;
				this.messages = [];
				this.updateDom(0);
				return;
			}
			if (payload && payload.success) {
				this.authenticated = true;
				this.messages = payload.messages || [];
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
			if (this.authenticated && (!this.loaded || this.messages.length === 0)) {
				this.getData();
			}
		} else if (notification === "DEU_AUTH_LOGOUT") {
			this.authenticated = false;
			this.loaded = false;
			this.messages = [];
			this.updateDom(0);
		}
	},

	getDom () {
		const wrapper = document.createElement("div");
		wrapper.className = "deu-msg-container";

		if (!this.authenticated) {
			wrapper.style.display = "none";
			return wrapper;
		}

		if (!this.loaded) {
			wrapper.innerHTML = `<div class="deu-msg-loading"><div class="deu-shimmer"><div class="deu-shimmer-line" style="width:82%"></div><div class="deu-shimmer-line" style="width:54%"></div><div class="deu-shimmer-line" style="width:66%"></div></div></div>`;
			return wrapper;
		}

		if (this.messages.length === 0) {
			wrapper.innerHTML = `<div class="deu-msg-empty dimmed xsmall">Aktif duyuru veya hoca mesajı bulunmuyor.</div>`;
			return wrapper;
		}

		const header = document.createElement("div");
		header.className = "deu-msg-header";
		header.innerHTML = `
			<div class="deu-msg-header-left">
				<i class="fa fa-bullhorn deu-msg-head-icon"></i>
				<span>SAKAİ DUYURULARI & MESAJLAR</span>
			</div>
			<span class="deu-msg-count-badge">${this.messages.length} İleti</span>
		`;
		wrapper.appendChild(header);

		const list = document.createElement("div");
		list.className = "deu-msg-list";

		this.messages.slice(0, this.config.maxMessages).forEach((m) => {
			const isCancel = m.is_cancellation;
			const isRecent = m.is_recent;

			// 1 haftayı (7 günü) geçen duyuruları saptama
			let isOld = false;
			if (typeof m.is_within_7d !== "undefined") {
				isOld = !m.is_within_7d;
			} else if (m.date) {
				const msgDate = new Date(m.date);
				if (!isNaN(msgDate.getTime())) {
					const diffDays = (new Date() - msgDate) / (1000 * 60 * 60 * 24);
					isOld = diffDays > 7;
				}
			}

			const isKaynak = m.type === "KAYNAK";
			const typeLabel = isCancel ? "Ders İptali" : (isKaynak ? "Yeni Kaynak" : (isRecent ? "Yeni Mesaj" : "Duyuru"));
			const cardClass = isCancel ? "card-cancel" : (isOld ? "card-old" : (isRecent ? "card-recent" : "card-normal"));

			const card = document.createElement("div");
			card.className = `deu-msg-card ${cardClass}`;

			card.innerHTML = `
				<div class="deu-msg-top">
					<span class="deu-msg-chip ${isCancel ? 'chip-cancel' : ''}">[${typeLabel}]</span>
					<span class="deu-msg-sender">${m.sender}</span>
					<span class="deu-msg-date">${m.date || ""}</span>
				</div>
				<div class="deu-msg-subject ${isCancel ? 'subject-cancel' : ''}">${m.subject}</div>
				${m.body ? `<div class="deu-msg-body">${m.body}</div>` : ""}
				<div class="deu-msg-course">
					<i class="fa fa-book-reader deu-msg-course-icon"></i>
					<span>${m.course}</span>
				</div>
			`;
			list.appendChild(card);
		});

		wrapper.appendChild(list);
		return wrapper;
	}
});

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
				if (!this.authenticated && !this.loaded && this.messages.length === 0) return;
				this.authenticated = false;
				this.loaded = false;
				this.messages = [];
				this._lastDataSig = null;
				this.updateDom(0);
				return;
			}
			if (payload && payload.success) {
				const sig = JSON.stringify(payload);
				if (this.loaded && this._lastDataSig === sig) return;
				this._lastDataSig = sig;
				this.authenticated = true;
				const raw = payload.messages || [];
				const seen = new Set();
				const deduped = [];
				for (const m of raw) {
					const key = `${m.course || ""}_${m.subject || ""}_${m.date || ""}_${m.body || ""}`.trim().toLowerCase();
					if (!seen.has(key)) {
						seen.add(key);
						deduped.push(m);
					}
				}
				// Tarihe göre en yeni ilk gelecek şekilde sırala
				deduped.sort((a, b) => this.parseDateMs(b.date) - this.parseDateMs(a.date));
				this.messages = deduped;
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
			this.messages = [];
			this._lastDataSig = null;
			this.updateDom(0);
		}
	},

	parseDateMs (d) {
		if (!d) return 0;
		const str = String(d).trim();
		let m = str.match(/^(\d{4})-(\d{1,2})-(\d{1,2})/);
		if (m) {
			return new Date(parseInt(m[1], 10), parseInt(m[2], 10) - 1, parseInt(m[3], 10)).getTime() || 0;
		}
		m = str.match(/^(\d{1,2})[./-](\d{1,2})[./-](\d{4})/);
		if (m) {
			return new Date(parseInt(m[3], 10), parseInt(m[2], 10) - 1, parseInt(m[1], 10)).getTime() || 0;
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
		const ms = new Date(str).getTime();
		return isNaN(ms) ? 0 : ms;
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

		const displayList = this.messages.slice(0, this.config.maxMessages);
		const newCount = displayList.filter(m => m.is_within_7d || m.is_recent).length;
		const badgeText = newCount > 0 ? `${newCount} YENİ` : `${displayList.length} İLETİ`;

		const header = document.createElement("div");
		header.className = "deu-msg-header";
		header.innerHTML = `
			<div class="deu-msg-header-left">
				<i class="fa fa-bullhorn deu-msg-head-icon"></i>
				<span>SAKAİ DUYURULARI & MESAJLAR</span>
			</div>
			<span class="deu-msg-count-badge">${badgeText}</span>
		`;
		wrapper.appendChild(header);

		const list = document.createElement("div");
		list.className = "deu-msg-list";

		displayList.forEach((m) => {
			const isCancel = Boolean(m.is_cancellation);
			const isRecent = Boolean(m.is_recent);

			// 1 haftayı (7 günü) geçen duyuruları saptama:
			// Son 1 haftanınkiler beyaz/parlak, 1 haftayı geçenler soluk renkte
			let isWithin7d = true;
			const msgMs = this.parseDateMs(m.date);
			if (msgMs > 0) {
				const diffDays = (Date.now() - msgMs) / (1000 * 60 * 60 * 24);
				isWithin7d = diffDays <= 7.5 && diffDays >= -1;
			} else if (typeof m.is_within_7d === "boolean") {
				isWithin7d = m.is_within_7d;
			}
			const isOld = !isWithin7d;

			const isKaynak = m.type === "KAYNAK" || String(m.sender || "").includes("Kaynak");
			const typeLabel = isCancel ? "Ders İptali" : (isKaynak ? "Yeni Kaynak" : (isRecent ? "Yeni Mesaj" : "Duyuru"));
			const cardClass = isCancel ? "card-cancel" : (isOld ? "card-old" : "card-fresh");

			const card = document.createElement("div");
			card.className = `deu-msg-card ${cardClass}`;

			// Materyal bilgisi (örn: "3 yeni materyal", "10 yeni materyal")
			let materialInfo = "";
			if (m.body && /materyal/i.test(m.body)) {
				materialInfo = this.decodeEntities(m.body);
			} else if (m.subject && /materyal/i.test(m.subject)) {
				materialInfo = this.decodeEntities(m.subject);
			}

			// Kullanıcı kuralı: "Ders Kaynakları'nın sağına x yeni materyal yazması yeterli.
			// Onun altında Yeni ders kaynakları eklendi! kısmına gerek yok, x yeni materyal'i de onun sağına taşı"
			const isBoilerplateSubject = isKaynak || /yeni ders kaynakları eklendi/i.test(m.subject || "");
			const showSubject = !isBoilerplateSubject && m.subject && m.subject.trim().length > 0;
			const showBody = !isKaynak && m.body && m.body.trim().length > 0 && m.body !== materialInfo;

			card.innerHTML = `
				<div class="deu-msg-top">
					<div class="deu-msg-top-left">
						<span class="deu-msg-chip ${isCancel ? 'chip-cancel' : ''}">[${typeLabel}]</span>
						<span class="deu-msg-sender">${this.decodeEntities(m.sender || "Ders Kaynakları")}</span>
						${materialInfo ? `<span class="deu-msg-material-info">• ${materialInfo}</span>` : ""}
					</div>
					<span class="deu-msg-date">${this.decodeEntities(m.date || "")}</span>
				</div>
				${showSubject ? `<div class="deu-msg-subject ${isCancel ? 'subject-cancel' : ''}">${this.decodeEntities(m.subject)}</div>` : ""}
				${showBody ? `<div class="deu-msg-body">${this.decodeEntities(m.body)}</div>` : ""}
				<div class="deu-msg-course">
					<i class="fa fa-book-reader deu-msg-course-icon"></i>
					<span>${this.decodeEntities(m.course || "")}</span>
				</div>
			`;
			list.appendChild(card);
		});

		wrapper.appendChild(list);
		return wrapper;
	}
});

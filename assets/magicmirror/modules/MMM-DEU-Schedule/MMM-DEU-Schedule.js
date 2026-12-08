/* global Module, Log */

/**
 * ==============================================================================
 * DOKUZ EYLÜL ÜNİVERSİTESİ - AKILLI AYNA (IoT) MODÜLÜ: MMM-DEU-Schedule
 * ==============================================================================
 * Proje: DEÜ Yönetim Bilişim Sistemleri (YBS) Akıllı Ayna & IoT Konsolu
 * Modül Amacı:
 *   2. Sayfada (Ders Programı & Duyurular) DEÜ DEBİS sisteminden çekilen 5 günlük
 *   haftalık ders programını, büyük, detaylı ve okunaklı bir şekilde sunar.
 * ==============================================================================
 */

Module.register("MMM-DEU-Schedule", {
	defaults: {
		bridgeUrl: "http://127.0.0.1:5050",
		updateInterval: 1800000,
		animationSpeed: 400,
		maxCoursesPerDay: 5,
		showInstructor: true,
		showLocation: true,
		highlightToday: true
	},

	getStyles () {
		return ["MMM-DEU-Schedule.css"];
	},

	start () {
		Log.info(`[MMM-DEU-Schedule] Modül başlatıldı: ${this.name}`);
		this.authenticated = (typeof localStorage !== "undefined" && localStorage.getItem("deu_authenticated") === "true");
		this.scheduleData = null;
		this.loaded = false;
		this._lastDayKey = new Date().toDateString();

		this.sendSocketNotification("CONFIG", this.config);

		const interval = Math.max(60000, Number(this.config.updateInterval) || 120000);
		this.timer = setInterval(() => {
			const dayKey = new Date().toDateString();
			if (dayKey !== this._lastDayKey) {
				this._lastDayKey = dayKey;
				this._lastDataSig = null;
				if (this.loaded && this.scheduleData) {
					this.updateDom(0);
				}
			}
			if (this.authenticated) {
				this.sendSocketNotification("REFRESH_SCHEDULE", {});
			}
		}, interval);
	},

	socketNotificationReceived (notification, payload) {
		if (notification === "DEU_SCHEDULE_DATA") {
			if (payload && payload.authenticated === false) {
				if (!this.authenticated && !this.loaded && this.scheduleData === null) return;
				this.authenticated = false;
				this.loaded = false;
				this.scheduleData = null;
				this._lastDataSig = null;
				this.updateDom(0);
				return;
			}
			if (payload && payload.success) {
				const sig = JSON.stringify(payload);
				if (this.loaded && this._lastDataSig === sig) return;
				this._lastDataSig = sig;
				this.authenticated = true;
				this.scheduleData = payload;
				this.loaded = true;
				this.updateDom(0);
			}
		}
	},

	notificationReceived (notification, payload, sender) {
		if (notification === "DEU_AUTH_COMPLETED" || notification === "AUTH_SUCCESS" || notification === "DEU_FORCE_REFRESH") {
			this.authenticated = true;
			this.sendSocketNotification("REFRESH_SCHEDULE", {});
		} else if (notification === "DEU_PAGE_CHANGED") {
			if (this.authenticated && (!this.loaded || !this.scheduleData)) {
				this.sendSocketNotification("REFRESH_SCHEDULE", {});
			}
		} else if (notification === "DEU_AUTH_LOGOUT") {
			this.authenticated = false;
			this.loaded = false;
			this.scheduleData = null;
			this._lastDataSig = null;
			this.updateDom(0);
		}
	},

	getTodayName () {
		const dayNames = ["Pazar", "Pazartesi", "Salı", "Çarşamba", "Perşembe", "Cuma", "Cumartesi"];
		return dayNames[new Date().getDay()];
	},

	cleanLocationString (loc) {
		if (!loc) return "";
		let s = loc.trim();
		const parts = s.split(/\s*•\s*/);
		if (parts.length >= 2) {
			const dedupedParts = [];
			const seenParts = new Set();
			for (const p of parts) {
				const low = p.trim().toLocaleLowerCase("tr-TR");
				if (!seenParts.has(low)) {
					seenParts.add(low);
					dedupedParts.push(p.trim());
				}
			}
			s = dedupedParts.join(" • ");
		}
		const tokens = s.split(/\s+/);
		if (tokens.length >= 2 && tokens.length % 2 === 0) {
			const half = tokens.length / 2;
			const firstHalf = tokens.slice(0, half).join(" ");
			const secondHalf = tokens.slice(half).join(" ");
			if (firstHalf.toLocaleLowerCase("tr-TR") === secondHalf.toLocaleLowerCase("tr-TR")) {
				return firstHalf;
			}
		}
		return s;
	},

	cleanCourseTitle (title) {
		if (!title) return "";
		return title.replace(/\s*\(dbi\)/gi, "").replace(/\s*\([a-z0-9]+\)$/i, "").trim();
	},

	toTitleCase (str) {
		if (!str) return "";
		return str.split(" ").map((word, idx) => {
			if (!word) return "";
			if (/^[A-ZÇĞİÖŞÜ]{2,4}$/.test(word) && !/^(VE|İLE|BİR|DERS|AMFİ|BLOK)$/i.test(word)) {
				return word;
			}
			if (idx > 0 && /^(ve|ile|veya|de|da)$/i.test(word)) {
				return word.toLocaleLowerCase("tr-TR");
			}
			if (/^(i|ii|iii|iv)$/i.test(word)) {
				return word.toUpperCase();
			}
			const first = word.charAt(0).toLocaleUpperCase("tr-TR");
			const rest = word.slice(1).toLocaleLowerCase("tr-TR");
			return first + rest;
		}).join(" ");
	},

	getDom () {
		const wrapper = document.createElement("div");
		wrapper.className = "deu-schedule-detailed";

		if (!this.authenticated) {
			wrapper.style.display = "none";
			return wrapper;
		}

		if (!this.loaded || !this.scheduleData) {
			wrapper.innerHTML = `
				<div class="deu-sc-header dimmed xsmall">Ders Programı</div>
				<div style="margin-top: 8px;"><div class="deu-shimmer"><div class="deu-shimmer-line" style="width:46%"></div><div class="deu-shimmer-line" style="width:92%"></div><div class="deu-shimmer-line" style="width:80%"></div><div class="deu-shimmer-line" style="width:68%"></div></div></div>
			`;
			return wrapper;
		}

		const days = this.scheduleData.days || [];
		const todayName = this.getTodayName();

		// Üst Başlık
		const header = document.createElement("div");
		header.className = "deu-sc-header";
		header.innerHTML = `
			<div class="deu-sc-title-line">
				<i class="fa fa-calendar-alt deu-sc-icon"></i>
				<span class="deu-sc-main-title">HAFTALIK DEBİS DERS PROGRAMI</span>
			</div>
			<div class="deu-sc-subtitle dimmed xsmall">5 Günlük Blok Ders ve Derslik Çizelgesi</div>
		`;
		wrapper.appendChild(header);

		// Tablo Akışı
		const listContainer = document.createElement("div");
		listContainer.className = "deu-sc-list";

		days.forEach((dayObj) => {
			const isToday = dayObj.day_name === todayName;
			const courses = dayObj.courses || [];

			const dayRow = document.createElement("div");
			dayRow.className = `deu-sc-row ${isToday && this.config.highlightToday ? "is-today" : ""}`;

			// Sol Sütun: Gün Adı
			const dayCol = document.createElement("div");
			dayCol.className = "deu-sc-day-col";

			let todayBadge = isToday ? `<span class="deu-sc-today-badge">Bugün</span>` : "";
			dayCol.innerHTML = `
				<span class="deu-sc-day-name ${isToday ? "bright" : "dimmed"}">${dayObj.day_name}</span>
				${todayBadge}
			`;
			dayRow.appendChild(dayCol);

			// Sağ Sütun: Dersler
			const coursesCol = document.createElement("div");
			coursesCol.className = "deu-sc-courses-col";

			if (courses.length === 0) {
				const emptyDiv = document.createElement("div");
				emptyDiv.className = "deu-sc-empty dimmed xsmall";
				emptyDiv.innerText = "Planlanmış ders bulunmuyor";
				coursesCol.appendChild(emptyDiv);
			} else {
				courses.slice(0, this.config.maxCoursesPerDay).forEach((c) => {
					const card = document.createElement("div");
					card.className = "deu-sc-card";

					const headline = document.createElement("div");
					headline.className = "deu-sc-headline";

					const rawTitle = this.cleanCourseTitle(c.full_name || c.title || "");
					const formattedTitle = this.toTitleCase(rawTitle);
					const statusBadge = c.devam_durumu ? `<span class="deu-sc-badge ${c.devam_durumu === 'MUAF' ? 'exempt' : 'mandatory'}">${c.devam_durumu}</span>` : "";

					headline.innerHTML = `
						<span class="deu-sc-title ${isToday ? "bright" : "normal"}">${formattedTitle}</span>
						<span class="deu-sc-time dimmed">${c.time_range}</span>
					`;
					card.appendChild(headline);

					const cleanLoc = this.cleanLocationString(c.location);
					const cleanInst = this.toTitleCase(c.instructor || "");

					if (cleanLoc || cleanInst || statusBadge) {
						const subline = document.createElement("div");
						subline.className = "deu-sc-subline dimmed xsmall";

						let parts = [];
						if (this.config.showLocation && cleanLoc) {
							parts.push(this.toTitleCase(cleanLoc));
						}
						if (this.config.showInstructor && cleanInst) {
							parts.push(cleanInst);
						}

						subline.innerHTML = `
							<span class="deu-sc-sub-text">${parts.join(" • ")}</span>
							${statusBadge}
						`;
						card.appendChild(subline);
					}

					coursesCol.appendChild(card);
				});
			}

			dayRow.appendChild(coursesCol);
			listContainer.appendChild(dayRow);
		});

		wrapper.appendChild(listContainer);
		return wrapper;
	}
});

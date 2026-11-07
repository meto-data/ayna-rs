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

		this.sendSocketNotification("CONFIG", this.config);
	},

	socketNotificationReceived (notification, payload) {
		if (notification === "DEU_SCHEDULE_DATA") {
			if (payload && payload.authenticated === false) {
				this.authenticated = false;
				this.loaded = false;
				this.scheduleData = null;
				this.updateDom(0);
				return;
			}
			if (payload && payload.success) {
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
			this.updateDom(0);
		}
	},

	getTodayName () {
		const dayNames = ["Pazar", "Pazartesi", "Salı", "Çarşamba", "Perşembe", "Cuma", "Cumartesi"];
		return dayNames[new Date().getDay()];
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

					const formattedTitle = this.toTitleCase(c.full_name || c.title || "");
					const statusBadge = c.devam_durumu ? `<span class="deu-sc-badge ${c.devam_durumu === 'MUAF' ? 'exempt' : 'mandatory'}">${c.devam_durumu}</span>` : "";
					headline.innerHTML = `
						<span class="deu-sc-time dimmed">${c.time_range}</span>
						<span class="deu-sc-title ${isToday ? "bright" : "normal"}">${formattedTitle}</span>
						${statusBadge}
					`;
					card.appendChild(headline);

					if (this.config.showLocation || this.config.showInstructor) {
						const subline = document.createElement("div");
						subline.className = "deu-sc-subline dimmed xsmall";

						let parts = [];
						if (this.config.showLocation && c.location) {
							parts.push(this.toTitleCase(c.location));
						}
						if (this.config.showInstructor && c.instructor) {
							parts.push(this.toTitleCase(c.instructor));
						}

						subline.innerText = parts.join(" • ");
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

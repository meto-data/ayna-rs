/* global Module, Log */

/**
 * ==============================================================================
 * DOKUZ EYLÜL ÜNİVERSİTESİ - AKILLI AYNA (IoT) MODÜLÜ: MMM-DEU-Exams
 * ==============================================================================
 * Modül Amacı:
 *   DEÜ İİBF sınav planlama sisteminden (köprü: /api/exams) öğrencinin kayıtlı
 *   derslerine ait YAKLAŞAN sınavları; tam ortalanmış, geniş ve detaylı bir
 *   görünümle (tarih, saat, öğretim üyesi, kontenjan, salon dağılımı ve salon
 *   gözetmenleri) sunar.
 *
 *   Veri varsa Navigation'a "DEU_EXAMS_AVAILABILITY" { available: true } yollar;
 *   böylece 4. sayfa "SINAV TAKVİMİ" olur, QR terminali 5. sayfaya kayar.
 *   Veri yoksa sayfa gizlenir ve QR terminali yeniden 4. sayfa olur.
 * ==============================================================================
 */

Module.register("MMM-DEU-Exams", {
	defaults: {
		bridgeUrl: "http://127.0.0.1:5050",
		updateInterval: 600000, // 10 dk
		maxExams: 8
	},

	getStyles () {
		return ["MMM-DEU-Exams.css"];
	},

	start () {
		this.authenticated = (typeof localStorage !== "undefined" && localStorage.getItem("deu_authenticated") === "true");
		this.data_ = null;
		this.loaded = false;
		this.lastAvailability = null;
		this.sendSocketNotification("CONFIG", this.config);

		const interval = Math.max(120000, Number(this.config.updateInterval) || 600000);
		this._lastDayKey = new Date().toDateString();
		this.timer = setInterval(() => {
			const dayKey = new Date().toDateString();
			if (dayKey !== this._lastDayKey) {
				this._lastDayKey = dayKey;
				this._lastDataSig = null;
			}
			if (this.authenticated) {
				this.sendSocketNotification("REFRESH_EXAMS", { force: false });
			}
		}, interval);
	},

	announceAvailability (available) {
		if (this.lastAvailability === available) return;
		this.lastAvailability = available;
		this.sendNotification("DEU_EXAMS_AVAILABILITY", { available });
	},

	socketNotificationReceived (notification, payload) {
		if (notification !== "DEU_EXAMS_DATA") return;
		if (!payload || payload.authenticated === false) {
			if (!this.authenticated && !this.loaded && this.data_ === null) return;
			this.authenticated = false;
			this.loaded = false;
			this.data_ = null;
			this._lastDataSig = null;
			this.announceAvailability(false);
			this.updateDom(0);
			return;
		}
		if (payload.success) {
			const sig = JSON.stringify(payload);
			this.authenticated = true;
			this.announceAvailability(Boolean(payload.available && payload.exams && payload.exams.length));
			if (this.loaded && this._lastDataSig === sig) return;
			this._lastDataSig = sig;
			this.data_ = payload;
			this.loaded = true;
			this.updateDom(0);
		}
	},

	notificationReceived (notification) {
		if (notification === "ALL_MODULES_STARTED" && this.lastAvailability !== null) {
			this.sendNotification("DEU_EXAMS_AVAILABILITY", { available: this.lastAvailability });
		} else if (notification === "DEU_AUTH_COMPLETED" || notification === "DEU_FORCE_REFRESH") {
			this.authenticated = true;
			this.sendSocketNotification("REFRESH_EXAMS", { force: notification === "DEU_FORCE_REFRESH" });
		} else if (notification === "DEU_AUTH_LOGOUT") {
			this.authenticated = false;
			this.loaded = false;
			this.data_ = null;
			this._lastDataSig = null;
			this.announceAvailability(false);
			this.updateDom(0);
		}
	},

	esc (s) {
		return String(s == null ? "" : s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
	},

	toTitleCase (str) {
		if (!str) return "";
		return str.split(" ").map((w, i) => {
			if (!w) return "";
			if (/^(i|ii|iii|iv)$/i.test(w)) return w.toUpperCase();
			if (/^\([A-ZÇĞİÖŞÜ]{2,5}\)$/.test(w)) return w;
			if (i > 0 && /^(ve|ile|veya|de|da)$/i.test(w)) return w.toLocaleLowerCase("tr-TR");
			return w.charAt(0).toLocaleUpperCase("tr-TR") + w.slice(1).toLocaleLowerCase("tr-TR");
		}).join(" ");
	},

	countdown (days) {
		if (days === null || days === undefined) return { text: "", cls: "" };
		if (days === 0) return { text: "BUGÜN", cls: "is-today" };
		if (days === 1) return { text: "YARIN", cls: "is-soon" };
		if (days <= 3) return { text: `${days} GÜN KALDI`, cls: "is-soon" };
		return { text: `${days} GÜN KALDI`, cls: "" };
	},

	getDom () {
		const wrapper = document.createElement("div");
		wrapper.className = "deu-exams";

		if (!this.authenticated || !this.loaded || !this.data_ || !(this.data_.exams || []).length) {
			wrapper.style.display = "none";
			return wrapper;
		}

		const d = this.data_;
		const exams = d.exams.slice(0, this.config.maxExams);

		const offlineBadge = d.is_offline
			? `<span class="deu-ex-offline" title="Sınav sunucusuna ulaşılamadı, son yerel kayıt gösteriliyor"><i class="fa fa-cloud-download"></i>ÇEVRİM DIŞI${d.last_sync ? ` (${this.esc(d.last_sync)})` : ""}</span>`
			: (d.last_sync ? `<span class="deu-ex-sync">Son senk. ${this.esc(d.last_sync)}</span>` : "");

		const subParts = [d.week_label, d.term, d.exam_type, `${exams.length} Kayıtlı Ders Sınavı`].filter(Boolean);

		let html = `
			<div class="deu-ex-header">
				<div class="deu-ex-header-left">
					<div class="deu-ex-title-line">
						<i class="fa fa-file-signature deu-ex-icon"></i>
						<span class="deu-ex-main-title">FAKÜLTE SINAV TAKVİMİ VE SALON DAĞILIMI</span>
					</div>
					<div class="deu-ex-subtitle">${this.esc(subParts.join(" • "))}</div>
				</div>
				<div class="deu-ex-header-right">
					${offlineBadge}
				</div>
			</div>
			<div class="deu-ex-table-head">
				<div class="deu-ex-col-when">TARİH &amp; SAAT</div>
				<div class="deu-ex-col-course">DERS &amp; ÖĞRETİM ÜYESİ</div>
				<div class="deu-ex-col-rooms">SALONLAR, KONTENJAN &amp; GÖZETMENLER</div>
				<div class="deu-ex-col-cd">KALAN SÜRE</div>
			</div>
			<div class="deu-ex-list">
		`;

		exams.forEach((ex) => {
			const cd = this.countdown(ex.days_until);
			const dateParts = (ex.formatted_date || ex.date || "").split(" ");
			const shortDate = dateParts.slice(0, 3).join(" ");
			const teacher = (ex.teachers || []).join(", ") || "Belirtilmemiş";
			const metaItems = [`👨‍🏫 ${this.esc(teacher)}`];
			if (ex.count) metaItems.push(`${this.esc(ex.count)} Öğrenci`);
			if (ex.branch) metaItems.push(this.esc(ex.branch));

			const roomsHtml = (ex.rooms || []).map((r) => {
				const staffList = (r.staff || []).join(", ");
				const cap = r.students ? `${this.esc(r.students)} Öğr.` : "";
				return `
					<div class="deu-ex-room-line">
						<span class="deu-ex-room-badge">${this.esc(r.name)}${cap ? ` <small>(${cap})</small>` : ""}</span>
						<span class="deu-ex-room-staff">${staffList ? this.esc(staffList) : "Gözetmen belirtilmemiş"}</span>
					</div>
				`;
			}).join("");

			html += `
				<div class="deu-ex-row ${cd.cls}">
					<div class="deu-ex-col-when">
						<div class="deu-ex-date">${this.esc(shortDate)}</div>
						<div class="deu-ex-dow-time">
							<span class="deu-ex-dow">${this.esc(ex.day_of_week || "")}</span>
							<span class="deu-ex-sep">•</span>
							<span class="deu-ex-time">${this.esc(ex.start)}–${this.esc(ex.end)}</span>
						</div>
					</div>
					<div class="deu-ex-col-course">
						<div class="deu-ex-course-top">
							<span class="deu-ex-code">${this.esc(ex.code)}</span>
							<span class="deu-ex-name">${this.esc(this.toTitleCase(ex.name))}</span>
						</div>
						<div class="deu-ex-course-meta">
							<span class="deu-ex-teacher"><i class="fa fa-user-tie"></i> ${this.esc(teacher)}</span>
							${ex.count ? `<span class="deu-ex-sep">•</span><span>${this.esc(ex.count)} Öğrenci</span>` : ""}
							${ex.branch ? `<span class="deu-ex-sep">•</span><span>${this.esc(ex.branch)}</span>` : ""}
						</div>
					</div>
					<div class="deu-ex-col-rooms">
						${roomsHtml || `<span class="deu-ex-room-staff">Salon atanmadı</span>`}
					</div>
					<div class="deu-ex-col-cd">
						<span class="deu-ex-countdown-pill">${cd.text}</span>
					</div>
				</div>
			`;
		});

		html += "</div>";
		wrapper.innerHTML = html;
		return wrapper;
	}
});

/* global Module, Log */

/**
 * ==============================================================================
 * DOKUZ EYLÜL ÜNİVERSİTESİ - AKILLI AYNA (IoT) MODÜLÜ: MMM-DEU-Sakai
 * ==============================================================================
 * Proje: DEÜ Yönetim Bilişim Sistemleri (YBS) Akıllı Ayna Konsolu
 * Modül Amacı:
 *   Sakai LMS üzerinden öğrencinin en güncel yaklaşan ödevlerini, o güne ait
 *   derslerini (DEYSİS e-yoklama & muafiyet durumu ile), en son eğitmen
 *   duyuru/mesajlarını ve akıllı bildirim ikonu (fa-bell) ile sunar.
 *
 * Akademik & Mimari İlkeler:
 *   - %100 Modüler MagicMirror² Lifecycle standardı.
 *   - 24 saat kuralı: Eski iletiler için yanlış alarm veya "yeni" rozeti basmaz.
 *   - Bölümler arası nefes alan rahat yerleşim (20px+ margin).
 * ==============================================================================
 */

Module.register("MMM-DEU-Sakai", {
	defaults: {
		bridgeUrl: "http://127.0.0.1:5050",
		updateInterval: 2 * 60 * 1000, // 2 dakika (120 saniye)
		maxAssignments: 5,
		maxMessages: 3,
		showTodayCourses: true,
		showAttendance: true,
		showMessages: true
	},

	getStyles () {
		return ["MMM-DEU-Sakai.css"];
	},

	start () {
		Log.info(`[MMM-DEU-Sakai] Modül başlatıldı.`);
		this.authenticated = (typeof localStorage !== "undefined" && localStorage.getItem("deu_authenticated") === "true");
		this.assignments = [];
		this.todayCourses = [];
		this.messages = [];
		this.calendarEvents = [];
		this.notificationBadge = {
			alert_level: "normal",
			pulse: false,
			alert_text: "Sistem Güncel",
			has_assignment: false,
			has_message: false,
			has_cancellation: false
		};
		this.targetDayName = "Günün Dersleri";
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
		this.sendSocketNotification("FETCH_SAKAI_ASSIGNMENTS", {
			bridgeUrl: this.config.bridgeUrl
		});
	},

	socketNotificationReceived (notification, payload) {
		if (notification === "SAKAI_ASSIGNMENTS_DATA") {
			if (payload && payload.authenticated === false) {
				this.authenticated = false;
				this.loaded = false;
				this.assignments = [];
				this.todayCourses = [];
				this.messages = [];
				this.calendarEvents = [];
				this.updateDom(0);
				return;
			}
			if (payload && payload.success) {
				this.authenticated = true;
				this.assignments = payload.assignments || [];
				this.todayCourses = payload.today_courses || [];
				this.messages = payload.messages || [];
				this.calendarEvents = payload.calendar_events || [];
				this.notificationBadge = payload.notification_badge || {
					alert_level: "normal",
					pulse: false,
					alert_text: "Sistem Güncel"
				};
				this.targetDayName = payload.target_day_name || "Günün Dersleri";
				this.loaded = true;
				this.updateDom(0);
			}
		}
	},

	notificationReceived (notification, payload, sender) {
		if (notification === "DEU_AUTH_COMPLETED" || notification === "AUTH_SUCCESS" || notification === "DEU_SESSION_UPDATED" || notification === "DEU_FORCE_REFRESH") {
			this.authenticated = true;
			this.getData();
		} else if (notification === "DEU_PAGE_CHANGED") {
			if (this.authenticated && (!this.loaded || this.assignments.length === 0)) {
				this.getData();
			}
		} else if (notification === "DEU_AUTH_LOGOUT") {
			this.authenticated = false;
			this.loaded = false;
			this.assignments = [];
			this.todayCourses = [];
			this.messages = [];
			this.calendarEvents = [];
			this.updateDom(0);
		}
	},

	getDom () {
		const wrapper = document.createElement("div");
		wrapper.className = "deu-sakai-dashboard";

		if (!this.authenticated) {
			wrapper.style.display = "none";
			return wrapper;
		}

		if (!this.loaded) {
			wrapper.innerHTML = `<div class="deu-sk-loading"><div class="deu-shimmer"><div class="deu-shimmer-line" style="width:86%"></div><div class="deu-shimmer-line" style="width:58%"></div><div class="deu-shimmer-line" style="width:40%"></div></div></div>`;
			return wrapper;
		}

		// ----------------------------------------------------------------------
		// 1. BÖLÜM: YAKLAŞAN ÖDEVLER (MAX 4 SATIR)
		// ----------------------------------------------------------------------
		const asnSection = document.createElement("div");
		asnSection.className = "deu-sk-section deu-sk-asn-section";

		const asnHeader = document.createElement("div");
		asnHeader.className = "deu-sk-header";
		asnHeader.innerHTML = `<span>YAKLAŞAN ÖDEVLER</span><span class="deu-sk-count">${this.assignments.length} Ödev</span>`;
		asnSection.appendChild(asnHeader);

		const asnList = document.createElement("div");
		asnList.className = "deu-sk-list";

		if (this.assignments.length === 0) {
			asnList.innerHTML = `<div class="deu-sk-empty dimmed xsmall">Aktif veya teslim edilmemiş ödev bulunmuyor.</div>`;
		} else {
			this.assignments.slice(0, this.config.maxAssignments).forEach((asn) => {
				const item = document.createElement("div");
				item.className = `deu-sk-item ${asn.badge_class || ""}`;

				item.innerHTML = `
					<div class="deu-sk-left">
						<span class="deu-sk-title bright small">${asn.title}</span>
						<span class="deu-sk-course dimmed xsmall">${asn.course_name || "Sakai LMS"}</span>
					</div>
					<div class="deu-sk-right">
						<span class="deu-sk-date normal xsmall">${asn.due_date_text}</span>
						<span class="deu-sk-status ${asn.badge_class}">${asn.status}</span>
					</div>
				`;
				asnList.appendChild(item);
			});
		}
		asnSection.appendChild(asnList);
		wrapper.appendChild(asnSection);

		// ----------------------------------------------------------------------
		// 2. BÖLÜM: GÜNÜN DERSLERİ (DEYSİS E-YOKLAMA VE MUAFİYET BİLGİSİ İLE)
		// ----------------------------------------------------------------------
		if (this.config.showTodayCourses) {
			const courseSection = document.createElement("div");
			courseSection.className = "deu-sk-section deu-sk-courses-section";

			const courseHeader = document.createElement("div");
			courseHeader.className = "deu-sk-header";
			courseHeader.innerHTML = `<span>${this.targetDayName.toUpperCase()} DERSLERİ</span><span class="deu-sk-count">${this.todayCourses.length} Ders</span>`;
			courseSection.appendChild(courseHeader);

			const courseList = document.createElement("div");
			courseList.className = "deu-sk-list";

			if (this.todayCourses.length === 0) {
				courseList.innerHTML = `<div class="deu-sk-empty dimmed xsmall">Bugün için planlanmış ders bulunmuyor.</div>`;
			} else {
				this.todayCourses.slice(0, 5).forEach((c) => {
					const cItem = document.createElement("div");
					cItem.className = "deu-sk-item deu-sk-course-item";

					const att = c.attendance || {};
					const attSummary = att.summary_text || "";
					const attRemaining = att.remaining_text || "";
					const statusBadge = c.devam_durumu || att.exemption_badge || "ZORUNLU";
					const isExempt = statusBadge === "MUAF" || Boolean(att.is_exempt);
					const exemptClass = isExempt ? "exempt" : "mandatory";

					cItem.innerHTML = `
						<div class="deu-sk-left">
							<div class="deu-sk-title-row">
								<span class="deu-sk-title bright small">${c.code ? c.code + " " : ""}${c.title}</span>
								<span class="deu-sk-exempt-badge ${exemptClass}">${statusBadge}</span>
							</div>
							<div class="deu-sk-course dimmed xsmall">
								<span>${c.location} • ${c.instructor}</span>
							</div>
							${this.config.showAttendance && attSummary ? `
								<div class="deu-sk-att-row xsmall">
									<i class="fa fa-clipboard-check deu-sk-att-icon"></i>
									<span class="deu-sk-att-text">${attSummary}</span>
									${attRemaining ? `<span class="deu-sk-att-sep">•</span><span class="deu-sk-att-remaining">${attRemaining}</span>` : ""}
									${att.is_offline ? `
										<span class="deu-sk-att-sep">•</span>
										<span class="deu-sk-att-offline" title="DEYSİS çevrim dışı, son yerel kayıt gösteriliyor">
											<i class="fa fa-cloud-download" style="margin-right: 2px; font-size: 0.85em; opacity: 0.85;"></i>ÇEVRİM DIŞI${att.last_sync ? ` (${att.last_sync})` : ""}
										</span>
									` : ""}
								</div>
							` : ""}
						</div>
						<div class="deu-sk-right">
							<span class="deu-sk-time bright xsmall">${c.time_range}</span>
						</div>
					`;
					courseList.appendChild(cItem);
				});
			}
			courseSection.appendChild(courseList);
			wrapper.appendChild(courseSection);
		}

		// ----------------------------------------------------------------------
		// 3. BÖLÜM: GÜNÜN AJANDASI & GOOGLE TAKVİM (PAZARTESİ DERSLERİ ALTINDA)
		// ----------------------------------------------------------------------
		const calSection = document.createElement("div");
		calSection.className = "deu-sk-section deu-sk-cal-section";

		const calCount = this.calendarEvents ? this.calendarEvents.length : 0;
		const calHeader = document.createElement("div");
		calHeader.className = "deu-sk-header";
		calHeader.innerHTML = `<span><i class="fa fa-calendar-day deu-sk-icon-accent"></i> ${this.targetDayName.toUpperCase()} AJANDASI & TAKVİM</span><span class="deu-sk-count">${calCount} Etkinlik</span>`;
		calSection.appendChild(calHeader);

		const calList = document.createElement("div");
		calList.className = "deu-sk-list";

		if (!this.calendarEvents || this.calendarEvents.length === 0) {
			calList.innerHTML = `<div class="deu-sk-empty dimmed xsmall">Planlanmış takvim etkinliği bulunmuyor • Senkronize</div>`;
		} else {
			this.calendarEvents.slice(0, 3).forEach((ev) => {
				const evItem = document.createElement("div");
				evItem.className = "deu-sk-item deu-sk-cal-item";

				evItem.innerHTML = `
					<div class="deu-sk-left">
						<span class="deu-sk-title bright small">${ev.title}</span>
						${ev.description ? `<span class="deu-sk-course dimmed xsmall">${ev.description}</span>` : ""}
					</div>
					<div class="deu-sk-right">
						<span class="deu-sk-time bright xsmall">${ev.time_range}</span>
					</div>
				`;
				calList.appendChild(evItem);
			});
		}
		calSection.appendChild(calList);
		wrapper.appendChild(calSection);

		return wrapper;
	}
});

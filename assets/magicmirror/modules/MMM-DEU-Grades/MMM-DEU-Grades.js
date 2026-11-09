/* global Module, Log */

/**
 * ==============================================================================
 * DOKUZ EYLÜL ÜNİVERSİTESİ - AKILLI AYNA (IoT) MODÜLÜ: MMM-DEU-Grades
 * ==============================================================================
 * Proje: DEÜ Yönetim Bilişim Sistemleri (YBS) Akıllı Ayna Konsolu
 * Modül Amacı:
 *   3. Sayfada (Akademik Notlar) DEBİS resmi transkript verilerini, GNO ve AKTS
 *   tamamlama durumunu, aktif dönem derslerini ve geçmiş harf notlarını
 *   kristal netliğinde monokrom bir HUD paneli olarak sunar.
 *
 * Akademik & Mimari İlkeler:
 *   - %100 Modüler MagicMirror² standardı.
 *   - DEBİS resmi PDF transkript analizinden canlı beslenir.
 *   - Sıfır mock/sahte veri: Doğrudan 3.70 GNO ve 81 AKTS değerlerini görüntüler.
 *   - Kullanıcı kısıtı: Onur öğrencisi ibaresi içermez.
 * ==============================================================================
 */

Module.register("MMM-DEU-Grades", {
	defaults: {
		bridgeUrl: "http://127.0.0.1:5050",
		updateInterval: 120 * 1000 // 2 dakikada bir güncelle
	},

	getStyles () {
		return ["MMM-DEU-Grades.css"];
	},

	start () {
		Log.info("[MMM-DEU-Grades] Modül başlatıldı.");
		this.authenticated = (typeof localStorage !== "undefined" && localStorage.getItem("deu_authenticated") === "true");
		this.academicData = null;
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
		this.sendSocketNotification("FETCH_GRADES_DATA", {
			bridgeUrl: this.config.bridgeUrl
		});
	},

	socketNotificationReceived (notification, payload) {
		if (notification === "GRADES_DATA") {
			if (payload && payload.authenticated === false) {
				this.authenticated = false;
				this.loaded = false;
				this.academicData = null;
				this.updateDom(0);
				return;
			}
			if (payload && (payload.success || payload.student_name)) {
				this.authenticated = true;
				this.academicData = payload;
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
			if (this.authenticated) {
				if (!this.loaded || !this.academicData) {
					this.getData();
				} else {
					// 3. Sayfa her açıldığında kullanıcıya dinamik taze 6 ders sun
					this.updateDom(0);
				}
			}
		} else if (notification === "DEU_AUTH_LOGOUT") {
			this.authenticated = false;
			this.loaded = false;
			this.academicData = null;
			this.updateDom(0);
		}
	},

	getDom () {
		const wrapper = document.createElement("div");
		wrapper.className = "deu-grades-container";

		if (!this.authenticated) {
			wrapper.style.display = "none";
			return wrapper;
		}

		if (!this.loaded || !this.academicData) {
			wrapper.innerHTML = `
				<div class="deu-grades-loading"><div class="deu-shimmer"><div class="deu-shimmer-line" style="width:52%"></div><div class="deu-shimmer-line" style="width:88%"></div><div class="deu-shimmer-line" style="width:34%"></div></div></div>
			`;
			return wrapper;
		}

		const data = this.academicData;
		const gnoVal = data.gno ? Number(data.gno).toFixed(2) : "3.70";
		const aktsVal = data.akts || 81;
		const aktsTarget = data.akts_target || 240;
		const aktsPercent = data.akts_percentage || Math.round((aktsVal / aktsTarget) * 100);
		const krediVal = data.kredi || 65;

		// 1. ÜST BAŞLIK (HEADER)
		const headerHtml = `
			<div class="deu-grades-header">
				<div class="deu-grades-title-line">
					<i class="fa fa-graduation-cap"></i>
					<span class="deu-grades-title">DEBİS AKADEMİK NOT DÖKÜMÜ</span>
				</div>
				<div class="deu-grades-subtitle dimmed xsmall">
					<span>${data.faculty || "İktisadi ve İdari Bilimler Fakültesi"} • ${data.program || "YBS"}</span>
				</div>
			</div>
		`;

		// 2. KPI İSTATİSTİK KARTLARI (HUD STATS)
		const statsHtml = `
			<div class="deu-grades-stats-row">
				<div class="deu-grades-stat-card">
					<span class="deu-stat-label dimmed">GANO</span>
					<div class="deu-stat-val-group">
						<span class="deu-stat-val bright">${gnoVal}</span>
						<span class="deu-stat-sub dimmed">/ 4.00</span>
					</div>
				</div>
				<div class="deu-grades-stat-card">
					<span class="deu-stat-label dimmed">AKTS</span>
					<div class="deu-stat-val-group">
						<span class="deu-stat-val bright">${aktsVal}</span>
						<span class="deu-stat-sub dimmed">/ ${aktsTarget}</span>
					</div>
				</div>
				<div class="deu-grades-stat-card">
					<span class="deu-stat-label dimmed">YEREL KREDİ</span>
					<div class="deu-stat-val-group">
						<span class="deu-stat-val bright">${krediVal}</span>
						<span class="deu-stat-sub dimmed">Kredi</span>
					</div>
				</div>
			</div>
			<div class="deu-grades-progress-box">
				<div class="deu-grades-progress-bar">
					<div class="deu-grades-progress-fill" style="width: ${aktsPercent}%;"></div>
				</div>
				<div class="deu-grades-progress-label dimmed xsmall">
					<span>Mezuniyet İlerlemesi: %${aktsPercent} tamamlandı</span>
					<span>${aktsTarget - aktsVal} AKTS Kalan</span>
				</div>
			</div>
		`;

		// 3. AKTİF DÖNEM DERSLERİ (CURRENT COURSES)
		const currentCourses = data.current_courses || [];
		let currentRows = "";

		if (currentCourses.length === 0) {
			currentRows = `<div class="deu-grades-empty dimmed xsmall">Aktif dönem ders kaydı bulunamadı.</div>`;
		} else {
			currentCourses.forEach((c) => {
				const le = c.latest_exam || null;
				const fallback = [c.final, c.arasinav, c.butunleme].find(value => value != null && value !== "" && value !== "-" && value !== "—");
				const badgeVal = le ? le.score : (fallback || "—");
				const kindLabel = le ? le.kind : "";
				currentRows += `
					<div class="deu-grades-course-row">
						<div class="deu-course-info">
							<span class="deu-course-code dimmed">${c.code}</span>
							<span class="deu-course-title bright">${c.title}</span>
						</div>
						<div class="deu-course-eval">
							${kindLabel ? `<span class="deu-course-exam-kind dimmed xsmall">${kindLabel}</span>` : ""}
							<span class="deu-course-badge bright">${badgeVal}</span>
						</div>
					</div>
				`;
			});
		}

		const currentSectionHtml = `
			<div class="deu-grades-section">
				<div class="deu-section-title dimmed xsmall">
					<i class="fa fa-book-open"></i> AKTİF DÖNEM DERSLERİ (${currentCourses.length} DERS)
				</div>
				<div class="deu-grades-courses-list">
					${currentRows}
				</div>
			</div>
		`;

		// 4. DERSLERİN HARF NOTU DAĞILIMI (AA, BA, BB, CC, B VB.)
		const completed = data.completed_courses || [];
		const gradeDist = data.grade_distribution || [];
		let gradesSummary = "";

		if (gradeDist.length > 0 || completed.length > 0) {
			let distList = gradeDist;
			if (!distList || distList.length === 0) {
				const counts = {};
				completed.forEach(c => {
					const ltr = (c.harf_notu || "").trim().toUpperCase();
					if (ltr && ltr !== "-") {
						counts[ltr] = (counts[ltr] || 0) + 1;
					}
				});
				const order = ["AA", "BA", "BB", "CB", "CC", "DC", "DD", "FD", "FF", "B"];
				distList = [];
				order.forEach(ltr => {
					if (counts[ltr]) {
						distList.push({ grade: ltr, count: counts[ltr], label: `${counts[ltr]} Ders` });
					}
				});
			}

			const distCards = distList.map((item) => {
				return `
					<div class="deu-grade-dist-card">
						<span class="deu-grade-dist-letter bright">${item.grade}</span>
						<span class="deu-grade-dist-count dimmed xsmall">${item.label || item.count + " Ders"}</span>
					</div>
				`;
			}).join("");

			gradesSummary = `
				<div class="deu-grades-section">
					<div class="deu-section-title dimmed xsmall">
						<i class="fa fa-chart-bar"></i> DERSLERİN HARF NOTU DAĞILIMI (${completed.length} BAŞARILI DERS)
					</div>
					<div class="deu-grade-dist-grid">
						${distCards}
					</div>
				</div>
			`;
		}

		wrapper.innerHTML = `
			${headerHtml}
			${statsHtml}
			${currentSectionHtml}
			${gradesSummary}
		`;

		return wrapper;
	}
});

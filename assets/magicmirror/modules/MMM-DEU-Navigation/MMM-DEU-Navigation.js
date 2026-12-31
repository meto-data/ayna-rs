/* global Module, Log, MM */

/**
 * ==============================================================================
 * DOKUZ EYLÜL ÜNİVERSİTESİ - AKILLI AYNA (IoT) MODÜLÜ: MMM-DEU-Navigation
 * ==============================================================================
 * Proje: DEÜ Yönetim Bilişim Sistemleri (YBS) Akıllı Ayna & IoT Konsolu
 * Modül Amacı:
 *   Akıllı ayna ekranında klavye ok tuşları (← ve →), dokunmatik jestler veya
 *   Raspberry Pi donanım butonları / el hareket sensörleri ile sayfalar arasında
 *   akıcı, sinematik ve monokrom bir geçiş mimarisi sağlamak.
 * 
 * Akademik ve Mimari İlkeler:
 *   1. TAM MODÜLERLİK (Full Modularity):
 *      MagicMirror² çekirdek modül yaşam döngüsüne (Lifecycle: start, getDom,
 *      notificationReceived) %100 uyumludur. Hiçbir dış bağımlılık (npm library)
 *      gerektirmez; saf Web API ve Vanilla JavaScript mimarisiyle çalışır.
 * 
 *   2. İKİLİ ÇEVRESEL ERİŞİM (Dual Environmental Input):
 *      - Yerel Klavye Olayları: `window.addEventListener("keydown")` ile sol/sağ ok tuşları.
 *      - Uzaktan / Donanımsal Olaylar: WebSocket ve `PAGE_NEXT` / `PAGE_PREV` bildirimleri.
 * 
 *   3. DİNAMİK GÖRÜNÜRLÜK MATRİSİ (Visibility Matrix Routing):
 *      Aynanın saat ve hava durumu gibi sabit (HUD) bileşenlerini ekranda tutarken,
 *      ders programı, not dökümü ve Sakai ödevleri gibi içerik modüllerini
 *      seçili sayfaya göre pürüzsüzce (fade in/out) yönetir.
 * ==============================================================================
 */

Module.register("MMM-DEU-Navigation", {

	/**
	 * 1. MODÜL VARSAYILANLARI (DEFAULTS)
	 * config.js üzerinden özelleştirilebilir parametreler.
	 */
	defaults: {
		animationSpeed: 600,             // Sayfa geçiş animasyon süresi (milisaniye)
		autoRotate: false,               // Belirli aralıklarla sayfaların kendi kendine dönmesi
		autoRotateInterval: 20000,       // Otomatik dönme süresi (20 saniye)
		showIndicator: true,             // Ekran altında sayfa noktalarını (● ○ ○) göster
		wsUrl: "ws://127.0.0.1:5050/ws", // Donanımsal jest/buton kontrolü için yerel köprü WebSocket'i
		
		// Her sayfada daima görünür kalacak çekirdek HUD modülleri
		fixedModules: [
			"clock",
			"weather",
			"MMM-DEU-Auth",
			"MMM-DEU-Navigation",
			"MMM-DEU-Commute",
			"alert"
		],

		// Sayfa haritası ve o sayfaya ait modül tanımları
		pages: [
			{
				id: "dashboard",
				name: "GÜNLÜK BAKIŞ",
				subtitle: "Ödevler, Günün Dersleri, Duyurular, Yemekhane & Fakülte",
				modules: ["MMM-DEU-Commute", "MMM-DEU-Messages", "MMM-DEU-Sakai", "MMM-DEU-Cafeteria", "MMM-DEU-IIBF", "MMM-DEU-Mail", "MMM-DEU-Sensor", "MMM-DEU-Gano"]
			},
			{
				id: "schedule",
				name: "HAFTALIK DERS PROGRAMI",
				subtitle: "5 Günlük DEBİS Çizelgesi & Derslik Bilgileri",
				modules: ["MMM-DEU-Commute", "MMM-DEU-Schedule", "MMM-DEU-Sensor", "MMM-DEU-Gano"]
			},
			{
				id: "grades",
				name: "AKADEMİK NOTLAR",
				subtitle: "DEBİS Not Dökümü & GNO",
				modules: ["MMM-DEU-Commute", "MMM-DEU-Grades", "MMM-DEU-Sensor", "MMM-DEU-Gano"]
			},
			{
				id: "exams",
				name: "SINAV TAKVİMİ",
				subtitle: "Sınav tarihleri, salon ve sıra bilgileri",
				modules: ["MMM-DEU-Commute", "MMM-DEU-Exams", "MMM-DEU-Sensor"],
				requires: "exams"
			},
			{
				id: "connect",
				name: "KONTROL TERMİNALİ",
				subtitle: "Öğrenci Oturumu & Telefon Bağlantı QR Kodu",
				modules: ["MMM-DEU-Auth", "MMM-DEU-Health", "MMM-DEU-SysRam", "MMM-DEU-Sensor", "MMM-DEU-Net"]
			}
		]
	},

	/**
	 * DİNAMİK SAYFA LİSTESİ
	 * `requires` alanı olan sayfalar (örn. "exams") yalnızca ilgili veri mevcutsa listeye girer.
	 * Sınav verisi yoksa "SINAV TAKVİMİ" atlanır ve QR terminali yeniden 4. sayfa olur.
	 */
	getPages () {
		const avail = this.availability || {};
		return (this.config.pages || []).filter((p) => !p.requires || avail[p.requires] === true);
	},

	getPageIndexById (id) {
		return this.getPages().findIndex((p) => p.id === id);
	},

	setAvailability (key, available) {
		if (!this.availability) this.availability = {};
		if (key === "exams" && typeof localStorage !== "undefined") {
			localStorage.setItem("deu_exams_available", available ? "true" : "false");
		}
		if (this.availability[key] === available) return;

		// Mevcut sayfayı kimliğiyle koru (liste değişince indeks kaymasın)
		const prevIdx = this.currentPage;
		const prev = this.getPages()[prevIdx];
		const prevId = prev ? prev.id : null;
		this.availability[key] = available;

		let idx = prevId ? this.getPageIndexById(prevId) : -1;
		if (idx < 0) idx = Math.min(this.currentPage, this.getPages().length - 1);
		this.currentPage = Math.max(0, idx);

		Log.info(`[MMM-DEU-Navigation] '${key}' durumu: ${available ? "VAR" : "YOK"} → ${this.getPages().length} sayfa.`);
		this.applyPageVisibility(this.currentPage, 0);
		this.updateDom(0);
		const activePage = this.getPages()[this.currentPage];
		if (activePage) {
			this.sendNotification("DEU_PAGE_CHANGED", {
				pageIndex: this.currentPage,
				pageId: activePage.id,
				pageName: activePage.name
			});
			if (this.authenticated && (prevId !== activePage.id || prevIdx !== this.currentPage) && this.socket && this.socket.readyState === WebSocket.OPEN) {
				try {
					this.socket.send(JSON.stringify({
						event: "PAGE_CHANGED",
						type: "PAGE_CHANGED",
						activePage: this.currentPage + 1,
						pageId: activePage.id
					}));
				} catch (e) {}
			}
		}
	},

	/**
	 * 2. STİL DOSYALARI
	 */
	getStyles () {
		return ["MMM-DEU-Navigation.css"];
	},

	/**
	 * 3. YAŞAM DÖNGÜSÜ: BAŞLANGIÇ (START)
	 */
	start () {
		const cachedExamsAvail = (typeof localStorage !== "undefined")
			? localStorage.getItem("deu_exams_available") !== "false"
			: true;
		this.availability = { exams: cachedExamsAvail }; // Koşullu sayfa verisi (örn. { exams: true })
		this._initialPageApplied = false;
		Log.info(`[MMM-DEU-Navigation] Başlatılıyor: Toplam ${this.getPages().length} sayfa kayıtlı.`);

		// 1. Tema ve Yönlendirmeyi anında localStorage'dan alıp body'ye uygula (Sıfır siyah/yeşil zıplaması)
		const cachedTheme = (typeof localStorage !== "undefined" && localStorage.getItem("deu_mirror_theme")) || "deu_green";
		const cachedOrientation = this.resolveEffectiveOrientation({
			orientation: (typeof localStorage !== "undefined" && localStorage.getItem("deu_mirror_orientation_pref")) || "auto"
		});

		document.body.classList.remove("theme-deu-black", "theme-deu-green", "theme-deu-light");
		document.body.classList.add(
			cachedTheme === "deu_black" ? "theme-deu-black"
				: cachedTheme === "deu_light" ? "theme-deu-light"
				: "theme-deu-green"
		);
		document.documentElement.style.setProperty(
			"--mm-accent",
			cachedTheme === "deu_black" ? "#ef4444" : cachedTheme === "deu_light" ? "#146354" : "#8edbd1"
		);

		document.body.classList.remove("orientation-16-9", "orientation-9-16");
		document.body.classList.add(cachedOrientation === "9:16" ? "orientation-9-16" : "orientation-16-9");

		const cachedAuth = (typeof localStorage !== "undefined" && localStorage.getItem("deu_authenticated") === "true");
		this.authenticated = cachedAuth;   // Kullanıcı oturumu açık mı?
		this.currentPage = 0;              // Aktif sayfa indeksi (0: Günlük, 1: Program, 2: Notlar, 3: Sınav Takvimi)
		this.isTransitioning = false;       // Çift basmayı önleyen debouncing bayrağı
		this.isTerminalModalOpen = false;   // Kontrol Terminali modal overlay durumu
		this.autoRotateTimer = null;
		this.pingInterval = null;

		// Klavye dinleyicisini global pencereye (window) bağla
		this.initKeyboardListener();

		// Arka plan köprüsünden donanım/jest sinyallerini dinlemek için WebSocket el sıkışması
		this.initHardwareWebSocket();

		// Arka plan dalga kanvasını (akilli_ayna topoğrafik silüet) başlat
		this.initLandscapeCanvas();

		// İlk açılışta REST ile ayarları çek (WebSocket beklenmeden)
		this.fetchInitialSettings();

		// Otomatik sayfa dönme istenmişse zamanlayıcıyı kur
		if (this.config.autoRotate && this.config.autoRotateInterval > 0) {
			this.startAutoRotate();
		}
	},

	async fetchInitialSettings () {
		try {
			const host = window.location.hostname || "127.0.0.1";
			const res = await fetch(`http://${host}:5050/api/config/mirror`);
			if (res.ok) {
				const data = await res.json();
				if (data && data.settings) {
					this.applyMirrorSettings(data.settings, null);
				}
			}
		} catch (e) {
			Log.debug("[MMM-DEU-Navigation] İlk REST ayarları okunamadı:", e);
		}
	},

	/**
	 * 4. KLAVYE ETKİLEŞİM DİNLEYİCİSİ (KEYBOARD EVENT LISTENER)
	 * Kullanıcının klavye sol (←) ve sağ (→) ok tuşlarına basışını yakalar.
	 * Ayrıca hızlı erişim için '1', '2', '3', '4' sayı tuşlarını da destekler.
	 */
	initKeyboardListener () {
		window.addEventListener("keydown", (event) => {
			if (!this.authenticated) {
				return; // Oturum açılmadan klavye ile sayfa değiştirilemez
			}

			// Kullanıcı bir input alanı içine yazı yazıyorsa navigasyonu tetikleme
			const tag = (event.target && event.target.tagName) ? event.target.tagName.toLowerCase() : "";
			if (tag === "input" || tag === "textarea") {
				return;
			}

			switch (event.key) {
				case "ArrowRight":
				case "Right":
				case "l": // Vim stili gezinme desteği
					event.preventDefault();
					this.nextPage();
					break;

				case "ArrowLeft":
				case "Left":
				case "h": // Vim stili gezinme desteği
					event.preventDefault();
					this.prevPage();
					break;

				case "1":
				case "2":
				case "3":
				case "4":
				case "5":
					const targetIndex = parseInt(event.key, 10) - 1;
					if (targetIndex >= 0 && targetIndex < this.getPages().length) {
						event.preventDefault();
						this.setPage(targetIndex);
					}
					break;

				case "c":
				case "C":
				case "t":
				case "T":
					event.preventDefault();
					this.toggleTerminalModal();
					break;

				case "Escape":
					if (this.isTerminalModalOpen) {
						event.preventDefault();
						this.toggleTerminalModal(false);
					}
					break;

				default:
					break;
			}
		});

		Log.info("[MMM-DEU-Navigation] Klavye dinleyicisi aktif edildi: [← / →] ve [1, 2, 3, 4]");
	},

	/**
	 * 5. DONANIMSAL KÖPRÜ BAĞLANTISI (WEBSOCKET LISTENER)
	 * Raspberry Pi üzerindeki fiziksel butonlar, mesafe veya el hareket sensörlerinden
	 * (gestures) gelen sayfa değiştirme sinyallerini dinler.
	 */
	initHardwareWebSocket () {
		try {
			this.socket = new WebSocket(this.config.wsUrl);
			this.socket.onopen = () => {
				Log.info("[MMM-DEU-Navigation] WebSocket bağlantısı açıldı.");
				if (this.pingInterval) clearInterval(this.pingInterval);
				this.pingInterval = setInterval(() => {
					if (this.socket && this.socket.readyState === WebSocket.OPEN) {
						try { this.socket.send(JSON.stringify({ type: "ping" })); } catch (e) {}
					}
				}, 25000);
			};

			this.socket.onmessage = (event) => {
				try {
					const data = JSON.parse(event.data);
					const evt = data.event || data.type;
                    if (evt === "AUTH_LOGOUT" || evt === "SESSION_EXPIRED" || (evt === "STATUS_INIT" && data.authenticated === false)) {
                        this.closeStudy();
                    }
                    const studyCommand = evt === "REMOTE_ACTION" ? data.payload?.action : evt;
                    if (studyCommand && this.studyAction(studyCommand, data.payload?.value)) return;

					if (evt === "SETTINGS_SYNC" && data.payload) {
						this.applyMirrorSettings(data.payload, data.patch_keys);
					} else if (evt === "STATUS_INIT") {
						if (data.authenticated && !this.authenticated) {
							this.authenticated = true;
							this.unlockAllModules();
						}
						if (data.settings) {
							this.applyMirrorSettings(data.settings, null);
						}
					} else if (evt === "REMOTE_ACTION" && data.payload) {
						if (data.payload.action === "TOGGLE_TERMINAL" || data.payload.action === "OPEN_TERMINAL") {
							this.toggleTerminalModal(true);
						} else if (data.payload.action === "CLOSE_TERMINAL") {
							this.toggleTerminalModal(false);
						} else if (data.payload.action === "NAV_NEXT") {
							if (this.authenticated) this.nextPage();
						} else if (data.payload.action === "NAV_PREV") {
							if (this.authenticated) this.prevPage();
						} else if (data.payload.action === "NAV_PAGE" && typeof data.payload.pageIndex === "number") {
							if (this.authenticated) this.setPage(data.payload.pageIndex);
						} else {
							this.handleRemoteAction(data.payload);
						}
					} else if (evt === "TOGGLE_TERMINAL" || evt === "OPEN_TERMINAL") {
						this.toggleTerminalModal(true);
					} else if (evt === "CLOSE_TERMINAL") {
						this.toggleTerminalModal(false);
					} else if (evt === "NAV_NEXT") {
						if (this.authenticated) this.nextPage();
					} else if (evt === "NAV_PREV") {
						if (this.authenticated) this.prevPage();
					} else if (evt === "NAV_PAGE" && typeof data.pageIndex === "number") {
						if (this.authenticated) this.setPage(data.pageIndex);
					}
				} catch (e) {
					// JSON olmayan ping mesajlarını yoksay
				}
			};

			this.socket.onclose = () => {
				if (this.pingInterval) clearInterval(this.pingInterval);
				// Kopma durumunda 8 sn sonra otomatik yeniden bağlan
				setTimeout(() => this.initHardwareWebSocket(), 8000);
			};
		} catch (err) {
			Log.debug("[MMM-DEU-Navigation] Donanım WebSocket soketi kurulamadı:", err);
		}
	},

	applyMirrorSettings (settings, patchKeys) {
		if (!settings) return;
		this._lastSettings = settings;
		this.savedSettings = settings;

		const hasPatchKeys = Array.isArray(patchKeys) && patchKeys.length > 0;
		const isOnlyPageEcho = hasPatchKeys && patchKeys.every((k) => k === "activePage" || k === "activePageId");

		// 1. Aktif Sayfa Geçişi: Kimlik (activePageId) önceye alınır —
		// sınav sayfası düşüp indeksler kaydığında bile doğru sayfa açılır.
		let pageSwitched = false;
		const isPageExplicitlyPatched = (patchKeys && (patchKeys.includes("activePage") || patchKeys.includes("activePageId"))) || !this._initialPageApplied;
		if (isPageExplicitlyPatched) {
			this._initialPageApplied = true;
			let targetIndex = -1;
			if (settings.activePageId) {
				targetIndex = this.getPageIndexById(settings.activePageId);
			}
			if (targetIndex < 0 && typeof settings.activePage === "number") {
				targetIndex = Math.max(0, Math.min(settings.activePage - 1, this.getPages().length - 1));
			}
			if (isOnlyPageEcho && this._layoutInitialized && targetIndex === this.currentPage) {
				if (this.studyFrame?.isConnected) this.syncStudyTheme();
				return;
			}
			if (targetIndex >= 0 && targetIndex !== this.currentPage) {
				if (this.authenticated) {
					this.setPage(targetIndex, false);
					pageSwitched = true;
				} else {
					this.currentPage = targetIndex;
				}
			}
		}

		// 2. Ekran Uyku / Karartma
		if (typeof settings.sleeping === "boolean") {
			document.body.classList.toggle("mirror-sleeping", settings.sleeping);
			this.syncLandscape?.();
			this.syncPanelShaderLoop?.();
		}

		// 3. Misafir / Gizlilik Modu
		if (typeof settings.privacyMode === "boolean") {
			document.body.classList.toggle("privacy-mode", settings.privacyMode);
		}

		// 4. Parlaklık (Dimmer) — %100'de filter uygulanmaz (WebKitGTK tam ekran GPU/CPU tasarrufu)
		if (typeof settings.brightness === "number") {
			const bVal = Math.max(0.15, Math.min(1.0, settings.brightness / 100));
			if (this._lastBrightness !== bVal) {
				this._lastBrightness = bVal;
				document.documentElement.style.setProperty("--mm-brightness", bVal);
				document.body.style.opacity = bVal >= 0.999 ? "" : String(bVal);
			}
		}

		// 5. Font Ölçeği (Tipografi)
		if (typeof settings.fontScale === "number" && this._lastFontScale !== settings.fontScale) {
			this._lastFontScale = settings.fontScale;
			document.documentElement.style.setProperty("--mm-font-scale", settings.fontScale);
		}

		// 6. Tema Vurgu Rengi ve Tema Sınıfı (Siyah / Yeşil / Aydınlık / Panel Senkron)
		const theme = settings.theme || "deu_black";
		const panelTheme = settings.panelTheme || null;
		const ptSig = theme === "sync" ? JSON.stringify(panelTheme || {}) : "";
		if (this._lastTheme !== theme || this._lastPanelThemeSig !== ptSig) {
			this._lastTheme = theme;
			this._lastPanelThemeSig = ptSig;
			document.body.classList.remove("theme-deu-black", "theme-deu-green", "theme-deu-light", "theme-panel-sync");
			if (theme === "deu_green") {
				document.body.classList.add("theme-deu-green");
				document.documentElement.style.setProperty("--mm-accent", "#8edbd1");
				this.clearSyncedPanelTheme();
			} else if (theme === "deu_light") {
				document.body.classList.add("theme-deu-light");
				document.documentElement.style.setProperty("--mm-accent", "#146354");
				this.clearSyncedPanelTheme();
			} else if (theme === "sync") {
				document.body.classList.add("theme-panel-sync");
				this.applySyncedPanelTheme(panelTheme);
			} else {
				document.body.classList.add("theme-deu-black");
				document.documentElement.style.setProperty("--mm-accent", "#ef4444");
				this.clearSyncedPanelTheme();
			}
			this.syncLandscape?.();
		}

		// 7. Ayna Yönü (Otomatik <12" Dikey, >=12" Yatay / 16:9 Yatay vs 9:16 Dikey)
		const orientPref = settings.orientation || "auto";
		const effectiveOrient = this.resolveEffectiveOrientation(settings);
		const orientChanged = this._lastOrientation !== effectiveOrient;
		if (orientChanged) {
			this._lastOrientation = effectiveOrient;
			document.body.classList.remove("orientation-16-9", "orientation-9-16");
			document.body.classList.add(effectiveOrient === "9:16" ? "orientation-9-16" : "orientation-16-9");
		}

		if (typeof localStorage !== "undefined") {
			localStorage.setItem("deu_mirror_theme", theme);
			localStorage.setItem("deu_mirror_orientation_pref", orientPref);
			localStorage.setItem("deu_mirror_orientation", effectiveOrient);
		}

		// 8. Canlı Not İğneleme (Şeffaf zemin, tema rengi, sıfır emoji)
		const stickyEnabled = Boolean(settings.stickyNote && settings.stickyNote.enabled && settings.stickyNote.text);
		const stickyText = stickyEnabled ? String(settings.stickyNote.text) : "";
		const stickySig = `${stickyEnabled ? 1 : 0}:${stickyText}`;
		if (this._lastStickySig !== stickySig) {
			this._lastStickySig = stickySig;
			let overlay = document.getElementById("deu-sticky-overlay");
			if (stickyEnabled) {
				if (!overlay) {
					overlay = document.createElement("div");
					overlay.id = "deu-sticky-overlay";
					document.body.appendChild(overlay);
				}
				const safeText = stickyText.replace(/</g, "&lt;").replace(/>/g, "&gt;");
				overlay.innerHTML = `<span class="sticky-text">${safeText}</span>`;
				overlay.style.display = "flex";
			} else if (overlay) {
				overlay.style.display = "none";
			}
		}

		// 9. Modül Görünürlük ve Polar Stack Kuşak Dizilimi: yalnızca yerleşim gerçekten değiştiyse uygula
		const modulesSig = JSON.stringify(settings.modules || {});
		const layoutsSig = JSON.stringify(settings.pageLayouts || {});
		const layoutAffected = !this._layoutInitialized
			|| orientChanged
			|| this._lastModulesSig !== modulesSig
			|| this._lastLayoutsSig !== layoutsSig
			|| !hasPatchKeys;
		this._lastModulesSig = modulesSig;
		this._lastLayoutsSig = layoutsSig;

		if (!pageSwitched && layoutAffected && typeof MM !== "undefined" && MM.getModules) {
			this.applyPageVisibility(this.currentPage, 0);
		}
		if (this.studyFrame?.isConnected) {
			this.syncStudyTheme();
		}
	},

	/**
	 * EKRAN YÖNÜ ÇÖZÜMLEYİCİSİ (<12" DİKEY / >=12" YATAY)
	 * Hyprland/tiling pencere bölünmelerinden etkilenmemek için `window.innerWidth` KULLANILMAZ;
	 * yalnızca DRM/EDID donanım tespiti (DietPi, Raspbian, Desktop Linux) ve fiziksel `window.screen` baz alınır.
	 */
	resolveEffectiveOrientation (settings) {
		const pref = (settings && settings.orientation) ? settings.orientation : "auto";
		if (pref === "16:9" || pref === "9:16") {
			return pref;
		}
		if (settings && settings.display) {
			if (settings.display.auto_orientation === "9:16" || settings.display.auto_orientation === "16:9") {
				return settings.display.auto_orientation;
			}
			if (typeof settings.display.diagonal_inches === "number" && settings.display.diagonal_inches > 0) {
				return (settings.display.diagonal_inches < 12.0) ? "9:16" : "16:9";
			}
		}
		if (typeof window !== "undefined" && window.screen) {
			const sw = window.screen.width || 1920;
			const sh = window.screen.height || 1080;
			if (sw < sh) {
				return "9:16";
			}
			if (Math.max(sw, sh) <= 1024 && Math.min(sw, sh) <= 600) {
				return "9:16";
			}
		}
		return "16:9";
	},

    syncStudyTheme () {
        const frame = this.studyFrame;
        if (!frame?.isConnected) return;
        const styles = document.documentElement.style;
        frame.contentWindow.postMessage({
            action: "STUDY_THEME",
            value: this._lastTheme || "deu_black",
            accent: styles.getPropertyValue("--mm-sync-primary") || styles.getPropertyValue("--mm-accent"),
            secondary: styles.getPropertyValue("--mm-accent"),
            background: styles.getPropertyValue("--mm-sync-bg"),
            scale: this._lastFontScale,
            panelThemeId: document.body.dataset.panelTheme || "",
            settings: this._lastSettings || this.savedSettings || null
        }, new URL(frame.src).origin);
    },

    showMirrorToast (text, durationMs = 2000) {
        if (this._toastTimer) {
            clearTimeout(this._toastTimer);
            this._toastTimer = null;
        }
        if (this._toastFadeTimer) {
            clearTimeout(this._toastFadeTimer);
            this._toastFadeTimer = null;
        }
        let el = document.getElementById("deu-mirror-toast");
        if (!el) {
            el = document.createElement("div");
            el.id = "deu-mirror-toast";
            document.body.appendChild(el);
        }
        const isLight = document.body.classList.contains("theme-deu-light");
        const isGreen = document.body.classList.contains("theme-deu-green");
        const bg = isLight
            ? "rgba(248, 250, 249, 0.92)"
            : isGreen
            ? "rgba(10, 28, 30, 0.88)"
            : "rgba(18, 18, 22, 0.88)";
        const fg = isLight ? "#111f1b" : isGreen ? "#e6f4f2" : "#f4f4f5";
        const border = isLight
            ? "rgba(17, 31, 27, 0.12)"
            : isGreen
            ? "rgba(142, 219, 209, 0.18)"
            : "rgba(255, 255, 255, 0.12)";
        const shadow = isLight
            ? "0 8px 24px rgba(0, 0, 0, 0.10)"
            : "0 10px 28px rgba(0, 0, 0, 0.45)";
        el.textContent = text;
        el.style.cssText = `position:fixed;bottom:56px;left:50%;transform:translateX(-50%) translateY(6px);z-index:9999;pointer-events:none;padding:9px 20px;border-radius:999px;background:${bg};color:${fg};border:1px solid ${border};box-shadow:${shadow};backdrop-filter:blur(12px);-webkit-backdrop-filter:blur(12px);font-size:13px;font-weight:500;letter-spacing:0.02em;white-space:nowrap;opacity:0;transition:opacity 180ms ease,transform 180ms ease;`;
        requestAnimationFrame(() => {
            if (!el.isConnected) return;
            el.style.opacity = "1";
            el.style.transform = "translateX(-50%) translateY(0)";
        });
        this._toastTimer = setTimeout(() => {
            this._toastTimer = null;
            el.style.opacity = "0";
            el.style.transform = "translateX(-50%) translateY(4px)";
            this._toastFadeTimer = setTimeout(() => {
                this._toastFadeTimer = null;
                if (el.isConnected) el.remove();
            }, 220);
        }, durationMs);
    },

    closeStudy () {
        document.body.classList.remove("has-study-overlay");
        this.studyDialog?.remove();
        this.studyDialog = null;
        this.studyFrame = null;
    },

    openStudyFrame (mode, paramKey, paramVal) {
        this.closeStudy();
        const base = new URL(this.config.wsUrl);
        base.protocol = base.protocol === "wss:" ? "https:" : "http:";
        const url = new URL("/study", base);
        url.searchParams.set("mode", mode);
        if (paramKey && paramVal) url.searchParams.set(paramKey, paramVal);
        url.searchParams.set("parent", location.origin);
        url.searchParams.set("theme", this._lastTheme || "deu_black");
        if (!this._studyMsgBound) {
            this._studyMsgBound = (event) => {
                if (!this.studyFrame || event.source !== this.studyFrame.contentWindow) return;
                if (event.data && event.data.action === "STUDY_EXIT") {
                    this.closeStudy();
                    fetch(new URL("/api/mirror/remote-action", url), {
                        method: "POST",
                        headers: {"Content-Type": "application/json"},
                        body: JSON.stringify({action: "STUDY_EXIT"})
                    }).catch(() => {});
                }
            };
            window.addEventListener("message", this._studyMsgBound);
        }
        const overlay = document.createElement("div");
        overlay.id = "mirror-study-overlay";
        overlay.className = "mirror-study-overlay";
        const frame = document.createElement("iframe");
        frame.title = "Ders çalışma ekranı";
        frame.setAttribute("allowtransparency", "true");
        frame.addEventListener("load", () => this.syncStudyTheme());
        frame.src = url.href;
        frame.style.cssText = "width:100%;height:100%;border:0;display:block;background:transparent;";
        overlay.append(frame);
        document.body.append(overlay);
        document.body.classList.add("has-study-overlay");
        this.studyDialog = overlay;
        this.studyFrame = frame;
    },

    studyAction (action, value) {
        if (action === "STUDY_EXIT" || action === "IR_EXIT") {
            if (this.studyDialog) {
                this.closeStudy();
                const base = new URL(this.config.wsUrl);
                base.protocol = base.protocol === "wss:" ? "https:" : "http:";
                fetch(new URL("/api/mirror/remote-action", base), {
                    method: "POST",
                    headers: {"Content-Type": "application/json"},
                    body: JSON.stringify({action: "STUDY_EXIT"})
                }).catch(() => {});
            }
            return true;
        }
        if (action === "STUDY_HUB" || (action === "IR_MENU" && !this.studyDialog)) {
            this.openStudyFrame("hub", null, null);
            return true;
        }
        if (action === "STUDY_OPEN") {
            this.openStudyFrame("reader", "note", value);
            return true;
        }
        if (action === "STUDY_TEST") {
            this.openStudyFrame("quiz", "test", value);
            return true;
        }
        if (action === "STUDY_QUIZ") {
            this.openStudyFrame(value ? "quiz" : "modules", value ? "course" : null, value || null);
            return true;
        }
        if (action === "STUDY_REVIEW") {
            this.openStudyFrame("review", null, null);
            return true;
        }
        if (!this.studyDialog) {
            if (action === "IR_RIGHT") {
                if (this.authenticated) this.nextPage();
                return true;
            }
            if (action === "IR_LEFT") {
                if (this.authenticated) this.prevPage();
                return true;
            }
            if (action === "IR_UP") {
                this.showMirrorToast("Veriler yenileniyor...", 2000);
                try {
                    const base = new URL(this.config.wsUrl);
                    base.protocol = base.protocol === "wss:" ? "https:" : "http:";
                    fetch(new URL("/api/mirror/remote-action", base), {
                        method: "POST",
                        headers: {"Content-Type": "application/json"},
                        body: JSON.stringify({action: "FORCE_REFRESH"})
                    }).catch(() => {});
                } catch (e) {}
                return true;
            }
            if (action.startsWith("IR_")) {
                return true;
            }
            return false;
        }
        const forwardable = [
            "IR_UP", "IR_DOWN", "IR_LEFT", "IR_RIGHT", "IR_OK", "IR_BACK", "IR_MENU",
            "IR_PICK", "IR_CH_UP", "IR_CH_DOWN", "IR_VOL_UP", "IR_VOL_DOWN",
            "NAV_NEXT", "NAV_PREV", "TOGGLE_TERMINAL", "FORCE_REFRESH",
            "STUDY_NEXT", "STUDY_PREV", "STUDY_MENU", "STUDY_CONFIRM", "STUDY_PICK",
            "STUDY_EXPLAIN", "STUDY_SCROLL_DOWN", "STUDY_SCROLL_UP", "STUDY_BACK"
        ];
        if (forwardable.includes(action) && this.studyFrame?.contentWindow) {
            this.studyFrame.contentWindow.postMessage({action, value}, new URL(this.studyFrame.src).origin);
            return true;
        }
        return false;
    },

	handleRemoteAction (payload) {
		if (!payload) return;
		if (payload.action === "FORCE_REFRESH") {
			Log.info("[MMM-DEU-Navigation] Canlı veri yenileme sinyali alındı.");
			this.sendNotification("DEU_FORCE_REFRESH");
		} else if (payload.action === "LOGOUT") {
			Log.info("[MMM-DEU-Navigation] Uzaktan çıkış sinyali alındı.");
			this.sendNotification("DEU_AUTH_LOGOUT");
		}
	},

	/**
	 * 6. SİSTEM BİLDİRİM DİNLEYİCİSİ (MAGICMIRROR NOTIFICATIONS)
	 * Diğer MagicMirror modüllerinden gelen sinyalleri dinler.
	 */
	notificationReceived (notification, payload, sender) {
		if (notification === "ALL_MODULES_STARTED" || notification === "DOM_OBJECTS_CREATED") {
			if (!this.authenticated) {
				this.lockAllModulesHidden();
			} else {
				this.applyPageVisibility(this.currentPage, 0);
			}
		} else if (notification === "DEU_AUTH_COMPLETED") {
			if (typeof localStorage !== "undefined") {
				localStorage.setItem("deu_authenticated", "true");
			}
			const wasAuth = this.authenticated;
			this.authenticated = true;
			if (!wasAuth) {
				this.unlockAllModules();
				let targetIndex = -1;
				if (this.savedSettings && this.savedSettings.activePageId) {
					targetIndex = this.getPageIndexById(this.savedSettings.activePageId);
				}
				if (targetIndex < 0 && this.savedSettings && typeof this.savedSettings.activePage === "number") {
					targetIndex = Math.max(0, Math.min(this.savedSettings.activePage - 1, this.getPages().length - 1));
				}
				this.currentPage = targetIndex >= 0 ? targetIndex : 0;
				this.applyPageVisibility(this.currentPage, 0);
				if (this.savedSettings) {
					this.applyMirrorSettings(this.savedSettings);
				}
				this.updateDom(0);
				const activePage = this.getPages()[this.currentPage];
				if (activePage) {
					this.sendNotification("DEU_PAGE_CHANGED", {
						pageIndex: this.currentPage,
						pageId: activePage.id,
						pageName: activePage.name
					});
				}
				if (this.config.autoRotate && this.config.autoRotateInterval > 0) {
					this.startAutoRotate();
				}
			}
		} else if (notification === "DEU_AUTH_LOGOUT") {
			if (typeof localStorage !== "undefined") {
				localStorage.removeItem("deu_authenticated");
			}
			this.authenticated = false;
			this.isTerminalModalOpen = false;
			this.currentPage = 0;
			this.stopAutoRotate();
			this.lockAllModulesHidden();
			this.updateDom(0);
		} else if (notification === "DEU_EXAMS_AVAILABILITY") {
			this.setAvailability("exams", Boolean(payload && payload.available));
		} else if (notification === "NAV_NEXT_PAGE") {
			if (this.authenticated) this.nextPage();
		} else if (notification === "NAV_PREV_PAGE") {
			if (this.authenticated) this.prevPage();
		} else if (notification === "NAV_SET_PAGE") {
			if (this.authenticated && payload && typeof payload.pageIndex === "number") {
				this.setPage(payload.pageIndex);
			}
		}
	},

	lockAllModulesHidden () {
		this.applyPageVisibility(this.currentPage, 0);
	},

	unlockAllModules () {
		this.applyPageVisibility(this.currentPage, 0);
	},

	/**
	 * 7. SAYFA DEĞİŞTİRME METOTLARI (CIRCULAR NAVIGATION)
	 */
	nextPage () {
		if (!this.authenticated || this.isTransitioning) return;
		const nextIndex = (this.currentPage + 1) % this.getPages().length;
		this.setPage(nextIndex);
	},

	prevPage () {
		if (!this.authenticated || this.isTransitioning) return;
		const prevIndex = (this.currentPage - 1 + this.getPages().length) % this.getPages().length;
		this.setPage(prevIndex);
	},

	setPage (index, notifyBridge = true) {
		const pages = this.getPages();
		if (!this.authenticated || index < 0 || index >= pages.length || index === this.currentPage) {
			return;
		}

		this.isTransitioning = true;
		this.isTerminalModalOpen = false;
		this.currentPage = index;

		// 1. Görünürlük matrisi: veri kartları sabit kalır, anlık geçiş yapılır (reflow/fade yok)
		this._pageSwitching = true;
		this.applyPageVisibility(this.currentPage, 0);
		this._pageSwitching = false;
		this.canvasHoldUntil = Date.now() + 250;

		// 2. Alt HUD göstergesini yerinde güncelle (200ms opacity fade-out/in yok)
		this.updateNavHudInPlace();

		// 3. Diğer modüllere sayfa değişim olayını duyur
		const activePage = pages[this.currentPage];
		this.sendNotification("DEU_PAGE_CHANGED", {
			pageIndex: this.currentPage,
			pageId: activePage.id,
			pageName: activePage.name
		});

		// 4. Donanım ve Mobil Köprüye aktif sayfa değişimini bildir
		if (notifyBridge && this.socket && this.socket.readyState === WebSocket.OPEN) {
			try {
				this.socket.send(JSON.stringify({
					event: "PAGE_CHANGED",
					type: "PAGE_CHANGED",
					activePage: this.currentPage + 1,
					pageId: activePage.id
				}));
			} catch (e) {}
		}

		// Kısa debounce kilidini kaldır
		setTimeout(() => {
			this.isTransitioning = false;
		}, 80);
	},

	updateNavHudInPlace () {
		const root = document.getElementById(this.identifier);
		const navBox = root ? root.querySelector(".deu-nav-container") : null;
		const pages = this.getPages();
		const activePage = pages[this.currentPage];
		if (!navBox || !activePage) {
			this.updateDom(0);
			return;
		}
		const dots = navBox.querySelectorAll(".deu-nav-dot");
		if (dots.length !== pages.length) {
			this.updateDom(0);
			return;
		}
		dots.forEach((dot, idx) => {
			dot.classList.toggle("active", idx === this.currentPage);
		});
		const titleEl = navBox.querySelector(".deu-nav-title");
		const subEl = navBox.querySelector(".deu-nav-subtitle");
		if (!titleEl || !subEl) {
			this.updateDom(0);
			return;
		}
		titleEl.textContent = activePage.name;
		subEl.textContent = `• ${activePage.subtitle}`;
	},

	toggleTerminalModal (forceState) {
		const activePage = this.getPages()[this.currentPage];
		const onConnectPage = Boolean(activePage && activePage.id === "connect");
		if (onConnectPage) {
			this.isTerminalModalOpen = false;
			this.applyPageVisibility(this.currentPage, 0);
			return;
		}
		const target = typeof forceState === "boolean" ? forceState : !this.isTerminalModalOpen;
		this.isTerminalModalOpen = target;
		Log.info(`[MMM-DEU-Navigation] Kontrol Terminali modal overlay durumu: ${target ? "AÇIK" : "KAPALI"}`);

		if (target) {
			this.stopAutoRotate();
		} else if (this.config.autoRotate && this.config.autoRotateInterval > 0) {
			this.startAutoRotate();
		}

		const authMod = MM.getModules().find(m => m.name === "MMM-DEU-Auth");
		if (authMod) {
			authMod.isTerminalPageActive = target;
			if (typeof authMod.updateDom === "function") authMod.updateDom(0);
			if (target) {
				authMod.show(200, () => {}, { force: true });
			} else if (this.authenticated) {
				authMod.hide(200, () => {}, { force: true });
			}
		}
		this.applyPageVisibility(this.currentPage, 0);
	},

	/**
	 * 8. AYNA ERGONOMİSİ - POLAR STACK KAPSAYICILARI VE GÖRÜNÜRLÜK MOTORU
	 * Aynanın merkezini (#mirror-center-void) kullanıcının kendi yansıması için
	 * fiziksel olarak korur; yalnızca aktif ve görünür modülleri #mirror-top-stack
	 * ve #mirror-bottom-stack içine sırasıyla yerleştirir.
	 */
	ensureMirrorStacks () {
		let container = document.getElementById("mirror-layout-container");
		if (!container) {
			container = document.createElement("div");
			container.id = "mirror-layout-container";
			container.className = "mirror-layout-container";
			document.body.appendChild(container);
		}
		let topStack = document.getElementById("mirror-top-stack");
		if (!topStack) {
			topStack = document.createElement("div");
			topStack.id = "mirror-top-stack";
			topStack.className = "region mirror-top-stack";
			container.appendChild(topStack);
		} else if (topStack.parentElement !== container) {
			container.appendChild(topStack);
		}

		let centerVoid = document.getElementById("mirror-center-void");
		if (!centerVoid) {
			centerVoid = document.createElement("div");
			centerVoid.id = "mirror-center-void";
			centerVoid.className = "region mirror-center-void";
			container.appendChild(centerVoid);
		} else if (centerVoid.parentElement !== container) {
			container.appendChild(centerVoid);
		}

		let bottomStack = document.getElementById("mirror-bottom-stack");
		if (!bottomStack) {
			bottomStack = document.createElement("div");
			bottomStack.id = "mirror-bottom-stack";
			bottomStack.className = "region mirror-bottom-stack";
			container.appendChild(bottomStack);
		} else if (bottomStack.parentElement !== container) {
			container.appendChild(bottomStack);
		}

		let parkingPool = document.getElementById("mirror-parking-pool");
		if (!parkingPool) {
			parkingPool = document.createElement("div");
			parkingPool.id = "mirror-parking-pool";
			parkingPool.className = "mirror-parking-pool";
			parkingPool.style.display = "none";
			document.body.appendChild(parkingPool);
		}

		if (!this._stackLayoutObserver && typeof MutationObserver !== "undefined") {
			let rafPending = false;
			const triggerReposition = () => {
				if (rafPending) return;
				rafPending = true;
				requestAnimationFrame(() => {
					rafPending = false;
					this.updateHorizontalCafeteriaPosition();
				});
			};
			this._stackLayoutObserver = new MutationObserver(triggerReposition);
			this._stackLayoutObserver.observe(container, {
				childList: true,
				subtree: true,
				characterData: true
			});
			window.addEventListener("resize", triggerReposition, { passive: true });
		}

		return { container, topStack, centerVoid, bottomStack, parkingPool };
	},

	applySyncedPanelTheme (panelTheme) {
		const BASE_SILK = [
			[0.03, 0.035, 0.03],
			[0.08, 0.42, 0.2],
			[0.78, 0.1, 0.17],
			[0.52, 0.07, 0.12]
		];
		const PALETTES = {
			default: { bg: "#05000d", primary: "#95ff50", secondary: "#7a6bae", wp: "Default", silk: BASE_SILK },
			surface: { bg: "#050505", primary: "#95ff50", secondary: "#7a6bae", wp: "Surface", silk: BASE_SILK },
			aero:    { bg: "#0a1c2a", primary: "#2f95d0", secondary: "#8cc63f", wp: "Aero", silk: null },
			blue:    { bg: "#0d0a12", primary: "#5d65ae", secondary: "#756790", wp: "Blue", silk: [[0.051, 0.039, 0.071], [0.231, 0.263, 0.549], [0.365, 0.396, 0.682], [0.459, 0.404, 0.565]] },
			teal:    { bg: "#0a0e12", primary: "#5dae8b", secondary: "#677c90", wp: "Teal", silk: [[0.039, 0.055, 0.071], [0.231, 0.549, 0.412], [0.365, 0.682, 0.545], [0.404, 0.486, 0.565]] },
			forest:  { bg: "#060a06", primary: "#4f7e4f", secondary: "#3f653f", wp: "Forest", silk: [[0.013, 0.027, 0.013], [0.234, 0.406, 0.242], [0.308, 0.492, 0.311], [0.252, 0.428, 0.252]] },
			mocha:   { bg: "#120f0a", primary: "#987a4e", secondary: "#907d67", wp: "Mocha", silk: [[0.071, 0.059, 0.039], [0.467, 0.349, 0.212], [0.596, 0.478, 0.306], [0.565, 0.49, 0.404]] },
			red:     { bg: "#130909", primary: "#ae5d65", secondary: "#9c605c", wp: "Red", silk: [[0.075, 0.035, 0.035], [0.549, 0.231, 0.263], [0.682, 0.365, 0.396], [0.612, 0.376, 0.361]] },
			pink:    { bg: "#120a11", primary: "#ae5d9c", secondary: "#906788", wp: "Pink", silk: [[0.071, 0.039, 0.067], [0.549, 0.231, 0.529], [0.682, 0.365, 0.612], [0.565, 0.404, 0.533]] },
			dark:    { bg: "#030303", primary: "#868686", secondary: "#575757", wp: "Dark", silk: [[0.012, 0.012, 0.012], [0.082, 0.082, 0.09], [0.24, 0.24, 0.26], [0.14, 0.14, 0.155]] },
			amoled:  { bg: "#000000", primary: "#ffffff", secondary: "#d4d4d4", wp: "AMOLED", silk: [[0, 0, 0], [0.02, 0.02, 0.02], [0.075, 0.075, 0.08], [0.04, 0.04, 0.045]] }
		};
		const AERO_BUBBLES = [
			{ left: "6%", size: "4.6vmin", duration: "24s", delay: "-4s", drift: "28px", opacity: 0.55 },
			{ left: "14%", size: "2.4vmin", duration: "19s", delay: "-11s", drift: "-18px", opacity: 0.48 },
			{ left: "22%", size: "5.8vmin", duration: "29s", delay: "-7s", drift: "34px", opacity: 0.42 },
			{ left: "31%", size: "3.1vmin", duration: "21s", delay: "-15s", drift: "-24px", opacity: 0.5 },
			{ left: "39%", size: "7.2vmin", duration: "34s", delay: "-20s", drift: "22px", opacity: 0.34 },
			{ left: "48%", size: "2.8vmin", duration: "18s", delay: "-6s", drift: "16px", opacity: 0.52 },
			{ left: "56%", size: "4.2vmin", duration: "25s", delay: "-13s", drift: "-30px", opacity: 0.46 },
			{ left: "63%", size: "6.4vmin", duration: "32s", delay: "-9s", drift: "26px", opacity: 0.38 },
			{ left: "71%", size: "2.2vmin", duration: "17s", delay: "-2s", drift: "-14px", opacity: 0.54 },
			{ left: "78%", size: "5.0vmin", duration: "27s", delay: "-17s", drift: "32px", opacity: 0.42 },
			{ left: "86%", size: "3.5vmin", duration: "22s", delay: "-8s", drift: "-22px", opacity: 0.48 },
			{ left: "93%", size: "6.0vmin", duration: "31s", delay: "-24s", drift: "-28px", opacity: 0.36 },
			{ left: "27%", size: "2.0vmin", duration: "16s", delay: "-12s", drift: "18px", opacity: 0.45 },
			{ left: "67%", size: "3.8vmin", duration: "23s", delay: "-19s", drift: "-20px", opacity: 0.44 },
			{ left: "82%", size: "2.6vmin", duration: "20s", delay: "-5s", drift: "14px", opacity: 0.5 },
			{ left: "11%", size: "5.2vmin", duration: "28s", delay: "-21s", drift: "24px", opacity: 0.38 }
		];
		const hexToRgb01 = (hex, fb) => {
			const clean = String(hex || "").trim();
			if (!/^#[0-9a-fA-F]{6}$/.test(clean)) return fb;
			return [
				parseInt(clean.slice(1, 3), 16) / 255,
				parseInt(clean.slice(3, 5), 16) / 255,
				parseInt(clean.slice(5, 7), 16) / 255
			];
		};
		const validHex = (v, fb) => (typeof v === "string" && /^#[0-9a-fA-F]{6}$/.test(v) ? v : fb);
		const pt = (panelTheme && typeof panelTheme === "object") ? panelTheme : {};
		const id = typeof pt.id === "string" ? pt.id : "default";
		const mode = ["shader", "themed", "plain", "off"].includes(pt.wallpaperMode) ? pt.wallpaperMode : "shader";
		const reduced = Boolean(window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches);
		const motion = pt.motion !== false && !reduced;
		const custom = pt.custom || {};
		const customBg = validHex(custom.background, "#08070d");
		const customAccent = validHex(custom.accent, "#95ff50");
		const customSecondary = validHex(custom.secondary, "#7c5cff");
		const pal = id === "custom"
			? (() => {
				const bg = hexToRgb01(customBg, [0.031, 0.027, 0.051]);
				const accent = hexToRgb01(customAccent, [0.584, 1, 0.314]);
				const secondary = hexToRgb01(customSecondary, [0.486, 0.361, 1]);
				return {
					bg: customBg,
					primary: customAccent,
					secondary: customSecondary,
					wp: "Default",
					silk: [bg, [secondary[0] * 0.68, secondary[1] * 0.68, secondary[2] * 0.68], accent, secondary]
				};
			})()
			: (PALETTES[id] || PALETTES.default);

		document.body.dataset.panelTheme = id;
		document.documentElement.style.setProperty("--mm-accent", pal.secondary);
		document.documentElement.style.setProperty("--mm-sync-bg", mode === "off" ? "#000000" : pal.bg);
		document.documentElement.style.setProperty("--mm-sync-primary", pal.primary);
		document.documentElement.style.setProperty("--mm-sync-secondary", pal.secondary);

		const ensureLayer = () => {
			let layer = document.getElementById("deu-sync-bg");
			if (!layer) {
				layer = document.createElement("div");
				layer.id = "deu-sync-bg";
				layer.setAttribute("aria-hidden", "true");
				layer.innerHTML = `
					<canvas id="deu-sync-canvas" class="deu-sync-canvas deu-sync-hidden"></canvas>
					<div id="deu-sync-silk-layers" class="deu-sync-silk-layers deu-sync-hidden">
						<canvas class="deu-sync-silk-layer l0" width="160" height="90"></canvas>
						<canvas class="deu-sync-silk-layer l1" width="160" height="90"></canvas>
						<canvas class="deu-sync-silk-layer l2" width="160" height="90"></canvas>
					</div>
					<div id="deu-sync-fallback" class="deu-sync-fallback deu-sync-hidden"></div>
					<img id="deu-sync-img" class="deu-sync-img deu-sync-hidden" alt="" decoding="async" />
					<div id="deu-sync-aero" class="deu-sync-aero deu-sync-hidden">
						<div class="deu-sync-aero-sky"></div>
						<div class="deu-sync-aero-ribbon"></div>
						<svg class="deu-sync-aero-ribbon-svg" viewBox="0 0 1440 900" preserveAspectRatio="none" aria-hidden="true">
							<defs>
								<linearGradient id="deu-aero-r1" x1="0%" y1="0%" x2="100%" y2="0%">
									<stop offset="0%" stop-color="rgba(160,240,255,0)" />
									<stop offset="30%" stop-color="rgba(140,235,255,0.68)" />
									<stop offset="68%" stop-color="rgba(160,255,210,0.52)" />
									<stop offset="100%" stop-color="rgba(160,240,255,0)" />
								</linearGradient>
								<linearGradient id="deu-aero-r2" x1="0%" y1="0%" x2="100%" y2="0%">
									<stop offset="0%" stop-color="rgba(120,210,255,0)" />
									<stop offset="45%" stop-color="rgba(220,252,255,0.56)" />
									<stop offset="78%" stop-color="rgba(140,226,184,0.44)" />
									<stop offset="100%" stop-color="rgba(120,210,255,0)" />
								</linearGradient>
								<linearGradient id="deu-aero-r3" x1="0%" y1="0%" x2="100%" y2="0%">
									<stop offset="0%" stop-color="rgba(255,255,255,0)" />
									<stop offset="50%" stop-color="rgba(255,255,255,0.42)" />
									<stop offset="100%" stop-color="rgba(255,255,255,0)" />
								</linearGradient>
							</defs>
							<path d="M-80 610 C 260 360, 560 760, 960 470 C 1220 290, 1380 410, 1540 280 L 1540 440 C 1340 560, 1180 430, 940 600 C 560 860, 240 500, -80 730 Z" fill="url(#deu-aero-r1)" />
							<path d="M-80 510 C 300 680, 620 290, 1020 510 C 1260 640, 1400 500, 1540 430 L 1540 520 C 1360 610, 1220 710, 980 590 C 620 400, 300 760, -80 600 Z" fill="url(#deu-aero-r2)" />
							<path d="M-80 558 C 320 460, 680 670, 1060 448 C 1260 330, 1400 370, 1540 318" fill="none" stroke="url(#deu-aero-r3)" stroke-width="3" />
						</svg>
						<div class="deu-sync-aero-sun"></div>
						<div class="deu-sync-aero-streak"></div>
						<div class="deu-sync-aero-horizon"></div>
						<div id="deu-sync-aero-bubbles" class="deu-sync-aero-bubbles"></div>
						<div class="deu-sync-aero-vignette"></div>
					</div>
					<div class="deu-sync-scrim"></div>
				`;
				document.body.insertBefore(layer, document.body.firstChild);
			}
			return layer;
		};

		const layer = ensureLayer();
		const canvas = document.getElementById("deu-sync-canvas");
		const silkLayers = document.getElementById("deu-sync-silk-layers");
		const fallback = document.getElementById("deu-sync-fallback");
		const img = document.getElementById("deu-sync-img");
		const aero = document.getElementById("deu-sync-aero");
		layer.className = `deu-sync-bg mode-${mode}${motion ? " is-motion" : ""}`;
		layer.style.backgroundColor = mode === "off" ? "#000000" : pal.bg;
		canvas.classList.add("deu-sync-hidden");
		silkLayers.classList.add("deu-sync-hidden");
		fallback.classList.add("deu-sync-hidden");
		img.classList.add("deu-sync-hidden");
		aero.classList.add("deu-sync-hidden");

		if (!this._syncShaderState) {
			this._syncShaderState = {
				gl: null,
				program: null,
				buffer: null,
				locs: null,
				bakeToken: 0,
				bakeTimer: 0,
				bakedSig: "",
				backend: "none",
				raf: 0,
				startTime: 0,
				currentPalette: null,
				targetPalette: null,
				failed: false,
				mode: "off",
				themeId: "",
				motion: false
			};
		}
		const st = this._syncShaderState;
		st.mode = mode;
		st.themeId = id;
		st.motion = motion;

		if (!this._syncVisBound) {
			this._syncVisBound = () => this.syncPanelShaderLoop();
			document.addEventListener("visibilitychange", this._syncVisBound);
		}
		if (!this._syncMqBound && window.matchMedia) {
			const mq = window.matchMedia("(prefers-reduced-motion: reduce)");
			this._syncMqBound = () => {
				if (this._lastTheme === "sync" && this._lastPanelThemeObj) {
					this.applySyncedPanelTheme(this._lastPanelThemeObj);
				}
			};
			if (mq.addEventListener) mq.addEventListener("change", this._syncMqBound);
		}
		this._lastPanelThemeObj = pt;

		if (mode === "off") {
			this.stopPanelShaderLoop();
			return;
		}

		if (mode === "themed" || mode === "plain") {
			this.stopPanelShaderLoop();
			const sub = mode === "plain" ? "plain/" : "";
			const bridgeOrigin = (() => {
				try {
					const u = new URL(this.config.wsUrl || "ws://127.0.0.1:5050/ws");
					return `http://${u.host}`;
				} catch (e) {
					return "http://127.0.0.1:5050";
				}
			})();
			const url = `${bridgeOrigin}/bridge-assets/wallpapers/${sub}${pal.wp}.webp`;
			img.classList.remove("deu-sync-hidden");
			if (img.dataset.src !== url) {
				img.classList.remove("is-loaded");
				img.dataset.src = url;
				img.onload = () => { if (img.dataset.src === url) img.classList.add("is-loaded"); };
				img.onerror = () => { img.classList.remove("is-loaded"); };
				img.src = url;
			} else if (img.complete && img.naturalWidth > 0) {
				img.classList.add("is-loaded");
			}
			return;
		}

		if (id === "aero") {
			this.stopPanelShaderLoop();
			const bubblesRoot = document.getElementById("deu-sync-aero-bubbles");
			if (bubblesRoot && !bubblesRoot.children.length) {
				AERO_BUBBLES.forEach((b) => {
					const span = document.createElement("span");
					span.className = "deu-sync-aero-bubble";
					span.style.left = b.left;
					span.style.width = b.size;
					span.style.height = b.size;
					span.style.opacity = String(b.opacity);
					span.style.animationDuration = b.duration;
					span.style.animationDelay = b.delay;
					span.style.setProperty("--drift", b.drift);
					bubblesRoot.appendChild(span);
				});
			}
			aero.classList.remove("deu-sync-hidden");
			aero.classList.toggle("is-still", !motion);
			return;
		}

		const palette = pal.silk || BASE_SILK;
		st.targetPalette = palette.map((c) => [c[0], c[1], c[2]]);
		if (!st.currentPalette) {
			st.currentPalette = palette.map((c) => [c[0], c[1], c[2]]);
		}
		if (this.ensurePanelShaderWebgl(canvas)) {
			st.backend = "webgl";
			canvas.classList.remove("deu-sync-hidden");
			if (!st.raf || !motion) {
				this.drawPanelShaderFrame(12.5, !motion);
			}
			this.syncPanelShaderLoop();
			return;
		}
		this.stopPanelShaderLoop();
		if (silkLayers) {
			st.backend = "baked";
			silkLayers.classList.remove("deu-sync-hidden");
			silkLayers.classList.toggle("is-motion", motion);
			this.bakePanelSilkLayers(silkLayers, palette);
			return;
		}

		st.backend = "css";
		this.stopPanelShaderLoop();
		fallback.classList.remove("deu-sync-hidden");
		fallback.classList.toggle("is-motion", motion);
		fallback.style.backgroundImage = `radial-gradient(58% 48% at 24% 30%, ${pal.secondary}88 0%, transparent 64%), radial-gradient(55% 48% at 78% 68%, ${pal.primary}77 0%, transparent 64%), radial-gradient(45% 40% at 52% 82%, ${pal.secondary}55 0%, transparent 70%), linear-gradient(160deg, ${pal.bg} 0%, #050507 100%)`;
	},

	ensurePanelShaderWebgl (canvas) {
		const st = this._syncShaderState;
		if (!st || st.failed) return false;
		if (st.gl && st.gl.canvas === canvas) return true;
		const vertSrc = `
attribute vec3 position;
attribute vec2 uv;
varying vec2 vUv;
void main() {
    vUv = uv;
    gl_Position = vec4(position, 1.0);
}`;
		const fragSrc = `
precision highp float;
uniform float uTime;
uniform vec2 uResolution;
uniform vec3 uColor0;
uniform vec3 uColor1;
uniform vec3 uColor2;
uniform vec3 uColor3;
varying vec2 vUv;
vec4 permute(vec4 x){return mod(((x*34.0)+1.0)*x, 289.0);}
vec4 taylorInvSqrt(vec4 r){return 1.79284291400159 - 0.85373472095314 * r;}
float snoise(vec3 v){
  const vec2  C = vec2(1.0/6.0, 1.0/3.0);
  const vec4  D = vec4(0.0, 0.5, 1.0, 2.0);
  vec3 i  = floor(v + dot(v, C.yyy));
  vec3 x0 = v - i + dot(i, C.xxx);
  vec3 g = step(x0.yzx, x0.xyz);
  vec3 l = 1.0 - g;
  vec3 i1 = min(g.xyz, l.zxy);
  vec3 i2 = max(g.xyz, l.zxy);
  vec3 x1 = x0 - i1 + C.xxx;
  vec3 x2 = x0 - i2 + C.yyy;
  vec3 x3 = x0 - D.yyy;
  i = mod(i, 289.0);
  vec4 p = permute(permute(permute(
             i.z + vec4(0.0, i1.z, i2.z, 1.0))
           + i.y + vec4(0.0, i1.y, i2.y, 1.0))
           + i.x + vec4(0.0, i1.x, i2.x, 1.0));
  float n_ = 0.142857142857;
  vec3  ns = n_ * D.wyz - D.xzx;
  vec4 j = p - 49.0 * floor(p * ns.z * ns.z);
  vec4 x_ = floor(j * ns.z);
  vec4 y_ = floor(j - 7.0 * x_);
  vec4 x = x_ * ns.x + ns.yyyy;
  vec4 y = y_ * ns.x + ns.yyyy;
  vec4 h = 1.0 - abs(x) - abs(y);
  vec4 b0 = vec4(x.xy, y.xy);
  vec4 b1 = vec4(x.zw, y.zw);
  vec4 s0 = floor(b0)*2.0 + 1.0;
  vec4 s1 = floor(b1)*2.0 + 1.0;
  vec4 sh = -step(h, vec4(0.0));
  vec4 a0 = b0.xzyw + s0.xzyw*sh.xxyy;
  vec4 a1 = b1.xzyw + s1.xzyw*sh.zzww;
  vec3 p0 = vec3(a0.xy,h.x);
  vec3 p1 = vec3(a0.zw,h.y);
  vec3 p2 = vec3(a1.xy,h.z);
  vec3 p3 = vec3(a1.zw,h.w);
  vec4 norm = taylorInvSqrt(vec4(dot(p0,p0), dot(p1,p1), dot(p2,p2), dot(p3,p3)));
  p0 *= norm.x; p1 *= norm.y; p2 *= norm.z; p3 *= norm.w;
  vec4 m = max(0.6 - vec4(dot(x0,x0), dot(x1,x1), dot(x2,x2), dot(x3,x3)), 0.0);
  m = m * m;
  return 42.0 * dot(m*m, vec4(dot(p0,x0), dot(p1,x1), dot(p2,x2), dot(p3,x3)));
}
void main() {
    vec2 p = vUv;
    float aspect = uResolution.x / uResolution.y;
    p.x = p.x * aspect;
    float t = uTime * 0.15;
    vec2 q;
    q.x = snoise(vec3(p * 1.5, t));
    q.y = snoise(vec3(p * 1.5 + vec2(5.2, 1.3), t * 1.1));
    vec2 r;
    r.x = snoise(vec3(p * 2.5 + q, t * 1.2));
    r.y = snoise(vec3(p * 2.5 + q + vec2(8.3, 2.8), t * 1.3));
    float f = snoise(vec3(p * 1.5 + r, t * 1.5));
    f = (f + 1.0) * 0.5;
    vec3 baseColor = mix(uColor0, uColor1, smoothstep(0.0, 0.7, f));
    baseColor = mix(baseColor, uColor2, smoothstep(0.4, 0.9, f));
    baseColor = mix(baseColor, uColor3, smoothstep(0.5, 1.0, (q.x + 1.0) * 0.5));
    baseColor += uColor2 * smoothstep(0.7, 1.0, f) * 0.5;
    float waveHeight = 0.3 + sin(p.x * 0.8 + t * 0.5) * 0.15;
    float bottomMask = smoothstep(waveHeight - 0.4, waveHeight + 0.4, vUv.y);
    float topMask = smoothstep(1.2, 0.7, vUv.y + sin(p.x * 1.2 - t) * 0.1);
    float mask = bottomMask * topMask;
    vec3 col = mix(uColor0, baseColor, mask);
    float grain = fract(sin(dot(gl_FragCoord.xy + uTime * 10.0, vec2(12.9898, 78.233))) * 43758.5453);
    col += (grain - 0.5) * 0.05;
    gl_FragColor = vec4(col, 1.0);
}`;
		let gl = null;
		try {
			const opts = { alpha: false, antialias: false, depth: false, stencil: false, powerPreference: "low-power", preserveDrawingBuffer: false };
			gl = canvas.getContext("webgl", opts) || canvas.getContext("experimental-webgl", opts);
		} catch (e) {
			gl = null;
		}
		if (!gl) { st.failed = true; return false; }
		try {
			const prevW = canvas.width, prevH = canvas.height;
			canvas.width = 4;
			canvas.height = 4;
			gl.viewport(0, 0, 4, 4);
			gl.clearColor(1.0, 0.0, 0.0, 1.0);
			gl.clear(gl.COLOR_BUFFER_BIT);
			const probe = new Uint8Array(4);
			gl.readPixels(2, 2, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, probe);
			const probeErr = gl.getError();
			canvas.width = prevW;
			canvas.height = prevH;
			if (probeErr !== 0 || probe[0] < 200) {
				st.failed = true;
				return false;
			}
		} catch (e) {
			st.failed = true;
			return false;
		}
		const compile = (type, src) => {
			const shader = gl.createShader(type);
			if (!shader) return null;
			gl.shaderSource(shader, src);
			gl.compileShader(shader);
			if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) { gl.deleteShader(shader); return null; }
			return shader;
		};
		const vs = compile(gl.VERTEX_SHADER, vertSrc);
		const fs = compile(gl.FRAGMENT_SHADER, fragSrc);
		if (!vs || !fs) { st.failed = true; return false; }
		const program = gl.createProgram();
		if (!program) { st.failed = true; return false; }
		gl.attachShader(program, vs);
		gl.attachShader(program, fs);
		gl.linkProgram(program);
		if (!gl.getProgramParameter(program, gl.LINK_STATUS)) { st.failed = true; return false; }
		const vertices = new Float32Array([-1, -1, 0, 0, 0, 1, -1, 0, 1, 0, -1, 1, 0, 0, 1, -1, 1, 0, 0, 1, 1, -1, 0, 1, 0, 1, 1, 0, 1, 1]);
		const buffer = gl.createBuffer();
		if (!buffer) { st.failed = true; return false; }
		gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
		gl.bufferData(gl.ARRAY_BUFFER, vertices, gl.STATIC_DRAW);
		const posLoc = gl.getAttribLocation(program, "position");
		const uvLoc = gl.getAttribLocation(program, "uv");
		gl.useProgram(program);
		if (posLoc >= 0) { gl.enableVertexAttribArray(posLoc); gl.vertexAttribPointer(posLoc, 3, gl.FLOAT, false, 20, 0); }
		if (uvLoc >= 0) { gl.enableVertexAttribArray(uvLoc); gl.vertexAttribPointer(uvLoc, 2, gl.FLOAT, false, 20, 12); }
		st.locs = {
			time: gl.getUniformLocation(program, "uTime"),
			resolution: gl.getUniformLocation(program, "uResolution"),
			colors: [0, 1, 2, 3].map((i) => gl.getUniformLocation(program, "uColor" + i))
		};
		st.gl = gl;
		st.program = program;
		st.buffer = buffer;
		canvas.addEventListener("webglcontextlost", (event) => {
			event.preventDefault();
			this.stopPanelShaderLoop();
			st.failed = true;
			st.gl = null;
			st.program = null;
			st.buffer = null;
			if (this._lastTheme === "sync" && this._lastPanelThemeObj) {
				this.applySyncedPanelTheme(this._lastPanelThemeObj);
			}
		}, false);
		return true;
	},

	drawPanelShaderFrame (elapsedSeconds, snapColors) {
		const st = this._syncShaderState;
		if (!st || !st.gl || !st.program || !st.locs || !st.currentPalette || !st.targetPalette) return;
		const gl = st.gl;
		const canvas = gl.canvas;
		if (!canvas) return;
		const lerp = snapColors ? 1 : 0.08;
		for (let i = 0; i < 4; i += 1) {
			for (let j = 0; j < 3; j += 1) {
				st.currentPalette[i][j] += (st.targetPalette[i][j] - st.currentPalette[i][j]) * lerp;
			}
		}
		const dpr = Math.min(window.devicePixelRatio || 1, 1);
		const scale = 0.45 * dpr;
		const width = Math.max(1, Math.floor(window.innerWidth * scale));
		const height = Math.max(1, Math.floor(window.innerHeight * scale));
		if (canvas.width !== width || canvas.height !== height) {
			canvas.width = width;
			canvas.height = height;
		}
		gl.viewport(0, 0, canvas.width, canvas.height);
		gl.useProgram(st.program);
		if (st.locs.time) gl.uniform1f(st.locs.time, elapsedSeconds);
		if (st.locs.resolution) gl.uniform2f(st.locs.resolution, canvas.width || 1, canvas.height || 1);
		for (let i = 0; i < 4; i += 1) {
			const loc = st.locs.colors[i];
			if (loc) gl.uniform3f(loc, st.currentPalette[i][0], st.currentPalette[i][1], st.currentPalette[i][2]);
		}
		gl.drawArrays(gl.TRIANGLES, 0, 6);
	},

	renderSilkToCanvas (canvas, palette, elapsedSeconds) {
		const ctx = canvas.getContext("2d", { alpha: false });
		if (!ctx) return;
		const W = canvas.width;
		const H = canvas.height;
		const imgData = ctx.createImageData(W, H);
		const data = imgData.data;
		const p0c = palette[0], p1c = palette[1], p2c = palette[2], p3c = palette[3];
		const C0 = 1 / 6, C1 = 1 / 3, N = 1 / 7, NSX = 2 * N, NSY = 0.5 * N - 1.0, N2 = N * N;
		const perm = (x) => { const v = ((x * 34.0) + 1.0) * x; return v - Math.floor(v / 289.0) * 289.0; };
		const m289 = (x) => x - Math.floor(x / 289.0) * 289.0;
		const grad = (p, xx, yy, zz) => {
			const m0 = 0.6 - (xx * xx + yy * yy + zz * zz);
			if (m0 <= 0.0) return 0.0;
			const j = p - 49.0 * Math.floor(p * N2);
			const x_ = Math.floor(j * N);
			const y_ = Math.floor(j - 7.0 * x_);
			const fx = x_ * NSX + NSY;
			const fy = y_ * NSX + NSY;
			const h = 1.0 - Math.abs(fx) - Math.abs(fy);
			const sh = h < 0.0 ? -1.0 : 0.0;
			const px = fx + (Math.floor(fx) * 2.0 + 1.0) * sh;
			const py = fy + (Math.floor(fy) * 2.0 + 1.0) * sh;
			const inv = 1.79284291400159 - 0.85373472095314 * (px * px + py * py + h * h);
			const m2 = m0 * m0;
			return (m2 * m2) * ((px * xx + py * yy + h * zz) * inv);
		};
		const snoise = (vx, vy, vz) => {
			const s = (vx + vy + vz) * C1;
			const ix0 = Math.floor(vx + s), iy0 = Math.floor(vy + s), iz0 = Math.floor(vz + s);
			const td = (ix0 + iy0 + iz0) * C0;
			const x0 = vx - ix0 + td, y0 = vy - iy0 + td, z0 = vz - iz0 + td;
			const gx = y0 <= x0 ? 1 : 0, gy = z0 <= y0 ? 1 : 0, gz = x0 <= z0 ? 1 : 0;
			const lx = 1 - gx, ly = 1 - gy, lz = 1 - gz;
			const i1x = gx < lz ? gx : lz, i1y = gy < lx ? gy : lx, i1z = gz < ly ? gz : ly;
			const i2x = gx > lz ? gx : lz, i2y = gy > lx ? gy : lx, i2z = gz > ly ? gz : ly;
			const ix = m289(ix0), iy = m289(iy0), iz = m289(iz0);
			const py0 = perm(perm(iz) + iy);
			const py1 = perm(perm(iz + i1z) + iy + i1y);
			const py2 = perm(perm(iz + i2z) + iy + i2y);
			const py3 = perm(perm(iz + 1) + iy + 1);
			return 42.0 * (
				grad(perm(py0 + ix), x0, y0, z0) +
				grad(perm(py1 + ix + i1x), x0 - i1x + C0, y0 - i1y + C0, z0 - i1z + C0) +
				grad(perm(py2 + ix + i2x), x0 - i2x + C1, y0 - i2y + C1, z0 - i2z + C1) +
				grad(perm(py3 + ix + 1), x0 - 0.5, y0 - 0.5, z0 - 0.5)
			);
		};
		const sstep = (e0, e1, x) => {
			let t = (x - e0) / (e1 - e0);
			if (t < 0) t = 0; else if (t > 1) t = 1;
			return t * t * (3 - 2 * t);
		};
		const t = elapsedSeconds * 0.15;
		const t11 = t * 1.1, t12 = t * 1.2, t13 = t * 1.3, t15 = t * 1.5;
		const aspect = window.innerWidth / Math.max(window.innerHeight, 1);
		let k = 0;
		for (let y = 0; y < H; y += 1) {
			const uvY = 1.0 - (y + 0.5) / H;
			const uvY15 = uvY * 1.5, uvY25 = uvY * 2.5;
			for (let x = 0; x < W; x += 1) {
				const px = ((x + 0.5) / W) * aspect;
				const px15 = px * 1.5, px25 = px * 2.5;
				const qx = snoise(px15, uvY15, t);
				const qy = snoise(px15 + 5.2, uvY15 + 1.3, t11);
				const rx = snoise(px25 + qx, uvY25 + qy, t12);
				const ry = snoise(px25 + qx + 8.3, uvY25 + qy + 2.8, t13);
				const f = (snoise(px15 + rx, uvY15 + ry, t15) + 1.0) * 0.5;
				const s1 = sstep(0.0, 0.7, f);
				const s2 = sstep(0.4, 0.9, f);
				const s3 = sstep(0.5, 1.0, (qx + 1.0) * 0.5);
				const boost = sstep(0.7, 1.0, f) * 0.5;
				const wh = 0.3 + Math.sin(px * 0.8 + t * 0.5) * 0.15;
				const mask = sstep(wh - 0.4, wh + 0.4, uvY) * sstep(1.2, 0.7, uvY + Math.sin(px * 1.2 - t) * 0.1);
				const br0 = p0c[0] + (p1c[0] - p0c[0]) * s1;
				const bg0 = p0c[1] + (p1c[1] - p0c[1]) * s1;
				const bb0 = p0c[2] + (p1c[2] - p0c[2]) * s1;
				const br1 = br0 + (p2c[0] - br0) * s2;
				const bg1 = bg0 + (p2c[1] - bg0) * s2;
				const bb1 = bb0 + (p2c[2] - bb0) * s2;
				const br2 = br1 + (p3c[0] - br1) * s3 + p2c[0] * boost;
				const bg2 = bg1 + (p3c[1] - bg1) * s3 + p2c[1] * boost;
				const bb2 = bb1 + (p3c[2] - bb1) * s3 + p2c[2] * boost;
				const cr = (p0c[0] + (br2 - p0c[0]) * mask) * 255;
				const cg = (p0c[1] + (bg2 - p0c[1]) * mask) * 255;
				const cb = (p0c[2] + (bb2 - p0c[2]) * mask) * 255;
				data[k] = cr < 0 ? 0 : (cr > 255 ? 255 : cr);
				data[k + 1] = cg < 0 ? 0 : (cg > 255 ? 255 : cg);
				data[k + 2] = cb < 0 ? 0 : (cb > 255 ? 255 : cb);
				data[k + 3] = 255;
				k += 4;
			}
		}
		ctx.putImageData(imgData, 0, 0);
	},

	bakePanelSilkLayers (container, palette) {
		const st = this._syncShaderState;
		if (!st) return;
		const sig = JSON.stringify(palette) + `|${window.innerWidth > window.innerHeight ? "L" : "P"}`;
		if (st.bakedSig === sig) return;
		st.bakedSig = sig;
		st.bakeToken += 1;
		if (st.bakeTimer) {
			clearTimeout(st.bakeTimer);
			st.bakeTimer = 0;
		}
		const token = st.bakeToken;
		const canvases = container.querySelectorAll("canvas.deu-sync-silk-layer");
		const times = [12.5, 16.5, 20.5];
		if (canvases[0]) this.renderSilkToCanvas(canvases[0], palette, times[0]);
		let idx = 1;
		const bakeNext = () => {
			if (st.bakeToken !== token || !canvases[idx]) {
				st.bakeTimer = 0;
				return;
			}
			this.renderSilkToCanvas(canvases[idx], palette, times[idx]);
			idx += 1;
			if (idx < canvases.length) {
				st.bakeTimer = setTimeout(bakeNext, 24);
			} else {
				st.bakeTimer = 0;
			}
		};
		if (canvases.length > 1) {
			st.bakeTimer = setTimeout(bakeNext, 24);
		}
	},

	stopPanelShaderLoop () {
		const st = this._syncShaderState;
		if (st && st.raf) {
			cancelAnimationFrame(st.raf);
			st.raf = 0;
		}
	},

	syncPanelShaderLoop () {
		const st = this._syncShaderState;
		if (!st) return;
		const paused = document.hidden || document.body.classList.contains("mirror-sleeping");
		const active = this._lastTheme === "sync" && st.mode === "shader" && st.themeId !== "aero" && st.motion && st.backend === "webgl" && st.gl;
		if (paused || !active) {
			this.stopPanelShaderLoop();
			return;
		}
		if (st.raf) return;
		st.startTime = performance.now();
		let lastFrame = 0;
		const tick = (now) => {
			if (document.hidden || document.body.classList.contains("mirror-sleeping") || this._lastTheme !== "sync" || st.mode !== "shader" || st.themeId === "aero" || !st.motion || st.backend !== "webgl" || !st.gl) {
				st.raf = 0;
				return;
			}
			if (now - lastFrame >= 42) {
				lastFrame = now;
				this.drawPanelShaderFrame(12.5 + (now - st.startTime) * 0.0013, false);
			}
			st.raf = requestAnimationFrame(tick);
		};
		st.raf = requestAnimationFrame(tick);
	},

	clearSyncedPanelTheme () {
		this.stopPanelShaderLoop();
		if (this._syncShaderState) {
			if (this._syncShaderState.bakeTimer) {
				clearTimeout(this._syncShaderState.bakeTimer);
				this._syncShaderState.bakeTimer = 0;
			}
			this._syncShaderState.bakeToken += 1;
			this._syncShaderState.bakedSig = "";
			if (this._syncShaderState.gl) {
				try {
					const ext = this._syncShaderState.gl.getExtension("WEBGL_lose_context");
					if (ext) ext.loseContext();
				} catch (e) {}
			}
			this._syncShaderState.gl = null;
			this._syncShaderState.program = null;
			this._syncShaderState.buffer = null;
			this._syncShaderState.locs = null;
			this._syncShaderState.backend = "none";
			this._syncShaderState.currentPalette = null;
			this._syncShaderState.targetPalette = null;
			this._syncShaderState.mode = "off";
			this._syncShaderState.failed = false;
		}
		this._lastPanelThemeObj = null;
		delete document.body.dataset.panelTheme;
		const layer = document.getElementById("deu-sync-bg");
		if (layer) layer.remove();
		document.documentElement.style.removeProperty("--mm-sync-bg");
		document.documentElement.style.removeProperty("--mm-sync-primary");
		document.documentElement.style.removeProperty("--mm-sync-secondary");
	},

	/**
	 * 16:9 Yatay Görünümde Yemekhane Menüsü'nü sol sütunda Sakai Duyuruları/Mesajları
	 * ile İİBF Duyuruları'nın tam dikey ortasına (midpoint) hizalar.
	 */
	updateHorizontalCafeteriaPosition () {
		const isVerticalMode = document.body.classList.contains("orientation-9-16");
		const activePage = this.getPages()[this.currentPage];
		const pageId = activePage ? activePage.id : "dashboard";

		let cafMod = null;
		let msgMod = null;
		let clockMod = null;
		let iibfMod = null;
		let sensorMod = null;

		if (typeof MM !== "undefined" && MM.getModules) {
			MM.getModules().enumerate((m) => {
				if (m.name === "MMM-DEU-Cafeteria") cafMod = m;
				else if (m.name === "MMM-DEU-Messages") msgMod = m;
				else if (m.name === "clock") clockMod = m;
				else if (m.name === "MMM-DEU-IIBF") iibfMod = m;
				else if (m.name === "MMM-DEU-Sensor") sensorMod = m;
			});
		}

		const cafEl = cafMod ? document.getElementById(cafMod.identifier) : null;
		if (!cafEl) return;

		if (isVerticalMode || pageId !== "dashboard" || !this.authenticated || cafEl.classList.contains("hidden")) {
			if (cafEl.dataset.deuFixedPos === "1") {
				cafEl.style.removeProperty("position");
				cafEl.style.removeProperty("left");
				cafEl.style.removeProperty("top");
				cafEl.style.removeProperty("width");
				cafEl.style.removeProperty("max-width");
				cafEl.style.removeProperty("margin");
				delete cafEl.dataset.deuFixedPos;
				delete cafEl.dataset.deuLastPos;
			}
			return;
		}

		const msgEl = msgMod ? document.getElementById(msgMod.identifier) : null;
		const clockEl = clockMod ? document.getElementById(clockMod.identifier) : null;
		const iibfEl = iibfMod ? document.getElementById(iibfMod.identifier) : null;
		const sensorEl = sensorMod ? document.getElementById(sensorMod.identifier) : null;

		const topAnchorEl = (msgEl && !msgEl.classList.contains("hidden") && msgEl.offsetHeight > 0) ? msgEl : clockEl;
		const bottomAnchorEl = (iibfEl && !iibfEl.classList.contains("hidden") && iibfEl.offsetHeight > 0) ? iibfEl : sensorEl;

		if (!topAnchorEl || !bottomAnchorEl) return;

		const topRect = topAnchorEl.getBoundingClientRect();
		const bottomRect = bottomAnchorEl.getBoundingClientRect();
		const cafHeight = cafEl.offsetHeight || 72;

		const leftPx = Math.round(topRect.left > 0 ? topRect.left : (bottomRect.left > 0 ? bottomRect.left : 44));
		const widthPx = Math.round(topRect.width > 100 ? topRect.width : (bottomRect.width > 100 ? bottomRect.width : 460));
		const availableGap = bottomRect.top - topRect.bottom;
		const midTop = Math.round(topRect.bottom + Math.max(6, (availableGap - cafHeight) / 2));

		const posSig = `${leftPx}:${midTop}:${widthPx}`;
		if (cafEl.dataset.deuFixedPos === "1" && cafEl.dataset.deuLastPos === posSig) {
			return;
		}
		cafEl.dataset.deuFixedPos = "1";
		cafEl.dataset.deuLastPos = posSig;
		cafEl.style.setProperty("position", "fixed", "important");
		cafEl.style.setProperty("left", `${leftPx}px`, "important");
		cafEl.style.setProperty("top", `${midTop}px`, "important");
		cafEl.style.setProperty("width", `${widthPx}px`, "important");
		cafEl.style.setProperty("max-width", `${widthPx}px`, "important");
		cafEl.style.setProperty("margin", "0", "important");
	},

	getDefaultPageLayout (pageId) {
		const defaults = {
			dashboard: {
				top: ["clock", "MMM-DEU-Commute", "MMM-DEU-Messages", "MMM-DEU-Sakai", "MMM-DEU-Cafeteria"],
				bottom: ["MMM-DEU-IIBF", "MMM-DEU-Mail", "MMM-DEU-Sensor", "MMM-DEU-Gano"]
			},
			schedule: {
				top: ["clock", "MMM-DEU-Commute", "MMM-DEU-Schedule"],
				bottom: ["MMM-DEU-Sensor", "MMM-DEU-Gano"]
			},
			grades: {
				top: ["clock", "MMM-DEU-Commute", "MMM-DEU-Grades"],
				bottom: ["MMM-DEU-Sensor", "MMM-DEU-Gano"]
			},
			exams: {
				top: ["clock", "MMM-DEU-Commute"],
				bottom: ["MMM-DEU-Exams", "MMM-DEU-Sensor"]
			},
			connect: {
				top: ["clock", "MMM-DEU-SysRam"],
				bottom: ["MMM-DEU-Sensor", "MMM-DEU-Net"]
			}
		};
		return defaults[pageId] || {
			top: ["clock", "MMM-DEU-Commute"],
			bottom: ["MMM-DEU-Sensor"]
		};
	},

	resolvePageLayoutLists (activePage) {
		const pageId = activePage ? activePage.id : "dashboard";
		const defLayout = this.getDefaultPageLayout(pageId);
		if (pageId === "dashboard" || pageId === "schedule") {
			return {
				top: [...defLayout.top],
				bottom: [...defLayout.bottom]
			};
		}
		const savedLayouts = (this.savedSettings && this.savedSettings.pageLayouts) || {};
		const rawLayout = savedLayouts[pageId] || defLayout;

		const filterMod = (m) => !(pageId === "dashboard" && m === "MMM-DEU-Schedule");

		const top = (Array.isArray(rawLayout.top) ? rawLayout.top : defLayout.top).filter(filterMod);
		const bottom = (Array.isArray(rawLayout.bottom) ? rawLayout.bottom : defLayout.bottom).filter(filterMod);

		const present = new Set([...top, ...bottom]);
		for (const m of defLayout.top) {
			if (!present.has(m) && filterMod(m)) {
				top.push(m);
				present.add(m);
			}
		}
		for (const m of defLayout.bottom) {
			if (!present.has(m) && filterMod(m)) {
				bottom.push(m);
				present.add(m);
			}
		}
		return { top, bottom };
	},

	syncStackChildren (stackEl, orderedEls) {
		for (let i = 0; i < orderedEls.length; i++) {
			const el = orderedEls[i];
			const current = stackEl.children[i] || null;
			if (current !== el) {
				stackEl.insertBefore(el, current);
			}
		}
	},

	applyPageVisibility (pageIndex, speed) {
		if (typeof MM === "undefined" || !MM.getModules) {
			return;
		}

		const activePage = this.getPages()[pageIndex];
		const pageId = activePage ? activePage.id : "dashboard";

		document.body.classList.remove("page-dashboard", "page-schedule", "page-grades", "page-exams", "page-connect");
		if (activePage && activePage.id) {
			document.body.classList.add(`page-${activePage.id}`);
		}

		const { top: topMods, bottom: bottomMods } = this.resolvePageLayoutLists(activePage);
		const layoutMods = new Set([...topMods, ...bottomMods]);
		const allowedModules = activePage ? (activePage.modules || []) : [];

		const isModuleEnabledByUser = (modName) => {
			if (!this.savedSettings || !this.savedSettings.modules) return true;
			return this.savedSettings.modules[modName] !== false;
		};

		const justShown = this._pageSwitching ? [] : null;
		const moduleMap = {};

		MM.getModules().enumerate((module) => {
			// Navigasyon göstergesi ve alert kendi bölgelerinde kalır
			if (module.name === "MMM-DEU-Navigation" || module.name === "alert") return;

			moduleMap[module.name] = module;
			const el = document.getElementById(module.identifier);
			const isDomHidden = el ? el.classList.contains("hidden") : false;

			if (module.name === "MMM-DEU-Auth") {
				const showTerminal = Boolean(this.authenticated && (pageId === "connect" || this.isTerminalModalOpen));
				if (module.isTerminalPageActive !== showTerminal) {
					module.isTerminalPageActive = showTerminal;
					if (typeof module.updateDom === "function") module.updateDom(0);
				}
				const shouldShowAuth = (!this.authenticated || showTerminal);
				if (shouldShowAuth) {
					if (module.hidden || isDomHidden) module.show(0, () => {}, { force: true });
				} else {
					if (!module.hidden || !isDomHidden) module.hide(0, () => {}, { force: true });
				}
				return;
			}

			// Oturum açılmamışsa saat + sağ üst RAM + orta QR & Sağlık + sol alt DHT22 + sağ alt Ağ & Hız göster
			if (!this.authenticated) {
				if (module.name === "clock" || module.name === "MMM-DEU-SysRam" || module.name === "MMM-DEU-Sensor" || module.name === "MMM-DEU-Net" || module.name === "MMM-DEU-Health") {
					const isEnabled = isModuleEnabledByUser(module.name);
					if (isEnabled) {
						if (module.hidden || isDomHidden) module.show(0, () => {}, { force: true });
					} else {
						if (!module.hidden || !isDomHidden) module.hide(0, () => {}, { force: true });
					}
				} else {
					if (!module.hidden || !isDomHidden) module.hide(0, () => {}, { force: true });
				}
				return;
			}

			// 1. Kullanıcı bu modülü ayarlardan kapattıysa daima gizle (saat dahil!)
			const userEnabled = isModuleEnabledByUser(module.name);
			if (!userEnabled) {
				if (!module.hidden || !isDomHidden) {
					module.hide(speed, () => {}, { force: true });
				}
				return;
			}

			// 2. Modül sabit HUD modülü mü veya aktif sayfanın diziliminde mi?
			const isFixed = this.config.fixedModules.includes(module.name);
			const isCurrentPage = allowedModules.includes(module.name) || layoutMods.has(module.name);
			const shouldShow = (isFixed || isCurrentPage) && !(pageId === "dashboard" && module.name === "MMM-DEU-Schedule");

			if (shouldShow) {
				if (module.hidden || isDomHidden) {
					module.show(speed, () => {}, { force: true });
					if (justShown) justShown.push(el);
				}
			} else {
				if (!module.hidden || !isDomHidden) {
					module.hide(speed, () => {}, { force: true });
				}
			}
		});

		// 3. Polar Stack Kuşak Yerleşimi: Hem 16:9 hem 9:16 modlarında #mirror-layout-container aktif
		const isVerticalMode = document.body.classList.contains("orientation-9-16");
		const { container, topStack, centerVoid, bottomStack, parkingPool } = this.ensureMirrorStacks();
		container.style.display = "flex";

		const topEls = [];
		const centerEls = [];
		const bottomEls = [];
		const placedIds = new Set();

		if (!this.authenticated) {
			for (const tName of ["clock", "MMM-DEU-SysRam"]) {
				const tm = moduleMap[tName];
				if (tm && !tm.hidden) {
					const tel = document.getElementById(tm.identifier);
					if (tel && !tel.classList.contains("hidden")) {
						topEls.push(tel);
						placedIds.add(tm.identifier);
					}
				}
			}
			const authMod = moduleMap["MMM-DEU-Auth"];
			if (authMod) {
				const authEl = document.getElementById(authMod.identifier);
				if (authEl) {
					centerEls.push(authEl);
					placedIds.add(authMod.identifier);
				}
			}
			const healthMod = moduleMap["MMM-DEU-Health"];
			if (healthMod && !healthMod.hidden) {
				const healthEl = document.getElementById(healthMod.identifier);
				if (healthEl && !healthEl.classList.contains("hidden")) {
					centerEls.push(healthEl);
					placedIds.add(healthMod.identifier);
				}
			}
			for (const bName of ["MMM-DEU-Sensor", "MMM-DEU-Net"]) {
				const bm = moduleMap[bName];
				if (bm && !bm.hidden) {
					const bel = document.getElementById(bm.identifier);
					if (bel && !bel.classList.contains("hidden")) {
						bottomEls.push(bel);
						placedIds.add(bm.identifier);
					}
				}
			}
		} else {
			for (const name of topMods) {
				const m = moduleMap[name];
				if (!m || m.hidden) continue;
				const el = document.getElementById(m.identifier);
				if (!el || el.classList.contains("hidden") || placedIds.has(m.identifier)) continue;
				if (name === "MMM-DEU-Auth" && pageId === "connect") {
					centerEls.push(el);
				} else if (!isVerticalMode && pageId === "dashboard" && name === "MMM-DEU-Cafeteria") {
					// 16:9 Yatay Görünümde Yemekhane Menüsü sol sütunda Sakai Mesajları ile İİBF Duyuruları'nın ortasında durur
					centerEls.push(el);
				} else {
					topEls.push(el);
				}
				placedIds.add(m.identifier);
			}
			for (const name of bottomMods) {
				const m = moduleMap[name];
				if (!m || m.hidden) continue;
				const el = document.getElementById(m.identifier);
				if (!el || el.classList.contains("hidden") || placedIds.has(m.identifier)) continue;
				if (name === "MMM-DEU-Auth" && pageId === "connect") {
					centerEls.push(el);
				} else {
					bottomEls.push(el);
				}
				placedIds.add(m.identifier);
			}
			if (pageId === "connect") {
				for (const cName of ["MMM-DEU-Auth", "MMM-DEU-Health"]) {
					const cm = moduleMap[cName];
					if (cm && !cm.hidden && !placedIds.has(cm.identifier)) {
						const cel = document.getElementById(cm.identifier);
						if (cel && !cel.classList.contains("hidden")) {
							centerEls.push(cel);
							placedIds.add(cm.identifier);
						}
					}
				}
			}
			if (this.isTerminalModalOpen) {
				const authMod = moduleMap["MMM-DEU-Auth"];
				if (authMod && !authMod.hidden && !placedIds.has(authMod.identifier)) {
					const authEl = document.getElementById(authMod.identifier);
					if (authEl && !authEl.classList.contains("hidden")) {
						centerEls.push(authEl);
						placedIds.add(authMod.identifier);
					}
				}
			}
		}

		this.syncStackChildren(topStack, topEls);
		this.syncStackChildren(centerVoid, centerEls);
		this.syncStackChildren(bottomStack, bottomEls);

		Object.values(moduleMap).forEach((m) => {
			if (!placedIds.has(m.identifier)) {
				const el = document.getElementById(m.identifier);
				if (el && el.parentElement !== parkingPool) {
					parkingPool.appendChild(el);
				}
			}
		});

		this._layoutInitialized = true;
		this.updateHorizontalCafeteriaPosition();
		this._lastShownWrappers = justShown || [];
	},

	/**
	 * 9. OTOMATİK DÖNME ZAMANLAYICISI (AUTO-ROTATE)
	 */
	startAutoRotate () {
		this.stopAutoRotate();
		this.autoRotateTimer = setInterval(() => {
			this.nextPage();
		}, this.config.autoRotateInterval);
	},

	stopAutoRotate () {
		if (this.autoRotateTimer) {
			clearInterval(this.autoRotateTimer);
			this.autoRotateTimer = null;
		}
	},

	/**
	 * 10. AKILLI AYNA DİNAMİK TOPOĞRAFİK SİLÜET KANVASI (LANDSCAPE WAVES)
	 * akilli_ayna.html'deki yavaş ve estetik tepe/dalga silüetlerini çizer.
	 */
	initLandscapeCanvas () {
		let canvas = document.getElementById("deu-landscape-canvas");
		if (!canvas) {
			canvas = document.createElement("canvas");
			canvas.id = "deu-landscape-canvas";
			document.body.appendChild(canvas);
		}

		const ctx = canvas.getContext("2d", { alpha: true });
		let width = 0, height = 0, dpr = 1;

		const resize = () => {
			const box = canvas.getBoundingClientRect();
			dpr = Math.min(window.devicePixelRatio || 1, 1.5) * 0.5;
			width = box.width || window.innerWidth;
			height = box.height || 220;
			canvas.width = Math.round(width * dpr);
			canvas.height = Math.round(height * dpr);
			ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
		};

		const hillY = (x, base, t, seed, amplitude) => {
			const u = x / Math.max(width, 1);
			return base
				+ Math.sin(u * 6.15 + t * 0.105 + seed) * amplitude * 0.55
				+ Math.sin(u * 12.7 - t * 0.073 + seed * 1.7) * amplitude * 0.24
				+ Math.sin(u * 2.8 + t * 0.048 + seed * 0.6) * amplitude * 0.42
				+ Math.sin(u * 19.4 + t * 0.037 + seed * 2.1) * amplitude * 0.08;
		};

		const drawHill = (base, t, seed, amplitude, colorTop, colorBottom, stroke) => {
			ctx.beginPath();
			ctx.moveTo(0, height);
			for (let x = 0; x <= width + 4; x += 4) {
				ctx.lineTo(x, hillY(x, base, t, seed, amplitude));
			}
			ctx.lineTo(width, height);
			ctx.closePath();
			const g = ctx.createLinearGradient(0, base - amplitude, 0, height);
			g.addColorStop(0, colorTop);
			g.addColorStop(1, colorBottom);
			ctx.fillStyle = g;
			ctx.fill();
			if (stroke) {
				ctx.beginPath();
				for (let x = 0; x <= width + 4; x += 4) {
					const y = hillY(x, base, t, seed, amplitude);
					if (x === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y);
				}
				ctx.strokeStyle = stroke;
				ctx.lineWidth = 0.75;
				ctx.stroke();
			}
		};

		let timer = null;
		let frame = null;
		const paused = () => document.hidden || document.body.classList.contains("mirror-sleeping") || document.body.classList.contains("theme-panel-sync");
		const draw = (now) => {
			frame = null;
			if (paused()) return;
			timer = setTimeout(() => {
				timer = null;
				this.syncLandscape();
			}, 500);
			if (this.canvasHoldUntil && Date.now() < this.canvasHoldUntil) return;
			if (!width || !height) resize();
			const t = now / 1000;
			ctx.clearRect(0, 0, width, height);

			const isGreen = document.body.classList.contains("theme-deu-green");
			const isLight = document.body.classList.contains("theme-deu-light");
			if (isGreen) {
				drawHill(height * 0.45, t, 1.1, height * 0.18, "rgba(46,103,103,.22)", "rgba(14,42,45,.02)", "rgba(81,141,137,.13)");
				drawHill(height * 0.59, t, 3.7, height * 0.17, "rgba(31,78,80,.23)", "rgba(8,28,31,.03)", "rgba(77,129,127,.10)");
				drawHill(height * 0.73, t, 5.2, height * 0.15, "rgba(22,58,61,.28)", "rgba(4,16,18,.03)", "rgba(75,116,115,.08)");
			} else if (isLight) {
				// Aydınlık tema: adaçayı, zeytin ve kum tonlarında katmanlı yumuşak tepeler
				drawHill(height * 0.45, t, 1.1, height * 0.18, "rgba(108,148,124,.13)", "rgba(108,148,124,0)", "rgba(58,102,80,.16)");
				drawHill(height * 0.59, t, 3.7, height * 0.17, "rgba(146,156,116,.12)", "rgba(146,156,116,0)", "rgba(104,112,74,.13)");
				drawHill(height * 0.73, t, 5.2, height * 0.15, "rgba(178,154,112,.10)", "rgba(178,154,112,0)", "rgba(140,112,68,.11)");
			} else {
				// Siyah temada saf ayna zeminine uyumlu ultra hafif duman/grafit silüeti
				drawHill(height * 0.45, t, 1.1, height * 0.18, "rgba(255,255,255,.02)", "rgba(0,0,0,.0)", "rgba(255,255,255,.03)");
				drawHill(height * 0.59, t, 3.7, height * 0.17, "rgba(255,255,255,.015)", "rgba(0,0,0,.0)", "rgba(255,255,255,.02)");
				drawHill(height * 0.73, t, 5.2, height * 0.15, "rgba(255,255,255,.01)", "rgba(0,0,0,.0)", "rgba(255,255,255,.015)");
			}
		};

		resize();
		window.addEventListener("resize", resize, { passive: true });
		this.syncLandscape = () => {
			if (paused()) {
				clearTimeout(timer);
				if (frame !== null) cancelAnimationFrame(frame);
				timer = frame = null;
			} else if (timer === null && frame === null) {
				frame = requestAnimationFrame(draw);
			}
		};
		document.addEventListener("visibilitychange", this.syncLandscape);
		this.syncLandscape();
	},

	/**
	 * 11. DOM OLUŞTURUCU (RENDER HUD INDICATOR)
	 * Ekranın alt kısmında saf monokrom (siyah-beyaz) HUD sayfa göstergesi üretir.
	 */
	getDom () {
		const wrapper = document.createElement("div");
		wrapper.className = "deu-nav-container";

		if (!this.authenticated || !this.config.showIndicator) {
			wrapper.style.display = "none";
			return wrapper;
		}

		const activePage = this.getPages()[this.currentPage];

		// Sayfa Noktaları (Indicators)
		const dotsWrapper = document.createElement("div");
		dotsWrapper.className = "deu-nav-dots";

		this.getPages().forEach((page, idx) => {
			const dot = document.createElement("span");
			dot.className = `deu-nav-dot ${idx === this.currentPage ? "active" : ""}`;
			dot.title = page.name;
			// Dokunmatik ayna desteği için tıklanabilirlik
			dot.addEventListener("click", () => this.setPage(idx));
			dotsWrapper.appendChild(dot);
		});

		// Başlık ve Yönlendirme İmzası
		const infoWrapper = document.createElement("div");
		infoWrapper.className = "deu-nav-info";

		infoWrapper.innerHTML = `
			<span class="deu-nav-arrow-hint" title="Önceki Sayfa (Sol Ok)">←</span>
			<span class="deu-nav-title">${activePage.name}</span>
			<span class="deu-nav-subtitle">• ${activePage.subtitle}</span>
			<span class="deu-nav-arrow-hint" title="Sonraki Sayfa (Sağ Ok)">→</span>
		`;

		wrapper.appendChild(dotsWrapper);
		wrapper.appendChild(infoWrapper);

		return wrapper;
	}
});

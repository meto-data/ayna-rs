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
				subtitle: "Yaklaşan Sınavlar, Salon Dağılımı & Gözetmenler",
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

		document.body.classList.remove("theme-deu-black", "theme-deu-green");
		document.body.classList.add(cachedTheme === "deu_black" ? "theme-deu-black" : "theme-deu-green");
		document.documentElement.style.setProperty("--mm-accent", cachedTheme === "deu_black" ? "#ef4444" : "#8edbd1");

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

		// 6. Tema Vurgu Rengi ve Tema Sınıfı (Siyah vs Yeşil)
		const theme = settings.theme || "deu_black";
		if (this._lastTheme !== theme) {
			this._lastTheme = theme;
			document.body.classList.remove("theme-deu-black", "theme-deu-green");
			if (theme === "deu_green") {
				document.body.classList.add("theme-deu-green");
				document.documentElement.style.setProperty("--mm-accent", "#8edbd1");
			} else {
				document.body.classList.add("theme-deu-black");
				document.documentElement.style.setProperty("--mm-accent", "#ef4444");
			}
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
		const paused = () => document.hidden || document.body.classList.contains("mirror-sleeping");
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
			if (isGreen) {
				drawHill(height * 0.45, t, 1.1, height * 0.18, "rgba(46,103,103,.22)", "rgba(14,42,45,.02)", "rgba(81,141,137,.13)");
				drawHill(height * 0.59, t, 3.7, height * 0.17, "rgba(31,78,80,.23)", "rgba(8,28,31,.03)", "rgba(77,129,127,.10)");
				drawHill(height * 0.73, t, 5.2, height * 0.15, "rgba(22,58,61,.28)", "rgba(4,16,18,.03)", "rgba(75,116,115,.08)");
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

/* global Module, Log */

/**
 * ==============================================================================
 * DOKUZ EYLÜL ÜNİVERSİTESİ - AKILLI AYNA (IoT) MODÜLÜ: MMM-DEU-Auth
 * ==============================================================================
 * Proje: DEÜ YBS Akıllı Konsol ve IoT HUD Ekranı
 * Modül Amacı:
 *   Akıllı Ayna (MagicMirror²) ilk açıldığında klavye/fare gerektirmeden,
 *   ekranın ortasında saf monokrom (siyah-beyaz) HUD temasına uygun bir QR kod
 *   ve yönlendirme metni üretir. Öğrenci telefonundan QR kodu okutup DEBİS ve Sakai
 *   girişini tamamladığı an, bu modül WebSocket sinyaliyle anında kendini gizler (hide)
 *   ve ayna normal çalışma moduna geçer.
 * 
 * Mimari Özellikler:
 *   1. SIFIR ARKA PLAN (No Background): Ayna camının yansıtma özelliğini kapatmamak
 *      için hiçbir kart, renkli zemin veya kutu kullanılmaz.
 *   2. MAGICMIRROR YERLEŞİK TİPOGRAFİSİ: Sağ üstteki hava durumu ve saat ile birebir
 *      aynı CSS değişkenleri (--font-primary, .bright, .normal, .dimmed, .light) kullanılır.
 *   3. MODÜLER VE REAKTİF: WebSocket olay dinleyicisi ile yerel köprü sunucusundan
 *      (FastAPI / 5050) gelen durum güncellemelerini anlık DOM'a yansıtır.
 * ==============================================================================
 */

Module.register("MMM-DEU-Auth", {

	/**
	 * 1. MODÜL VARSAYILAN YAPILANDIRMASI (DEFAULTS)
	 * config.js içerisinden bu parametreler override edilebilir.
	 */
	defaults: {
		bridgeUrl: "http://127.0.0.1:5050",     // Köprü HTTP API adresi
		wsUrl: "ws://127.0.0.1:5050/ws",        // Anlık durum WebSocket uç noktası
		qrSize: 180,                            // QR kod piksel boyutu
		animationSpeed: 1000,                   // DOM geçiş animasyon hızı (ms)
		hideDelayOnSuccess: 2200                // Giriş başarılı olunca gizlenme gecikmesi (ms)
	},

	/**
	 * 2. STİL DOSYALARI (CSS)
	 * MagicMirror çekirdek stillerini ezmeden sadece modüle özel şeffaf yerleşim kurallarını yükler.
	 */
	getStyles () {
		return ["MMM-DEU-Auth.css"];
	},

	/**
	 * 3. YAŞAM DÖNGÜSÜ: BAŞLANGIÇ (LIFECYCLE: START)
	 * Modül belleğe yüklendiğinde bir defa çalışır. Durum değişkenlerini ilklendirir
	 * ve köprü sunucusuna WebSocket bağlantısını başlatır.
	 */
	start () {
		Log.info(`[MMM-DEU-Auth] Modül başlatılıyor: ${this.name}`);

		// Dahili Durum (State) Yönetimi & localStorage Kalıcılığı
		const cachedAuth = (typeof localStorage !== "undefined" && localStorage.getItem("deu_authenticated") === "true");
		this.authenticated = cachedAuth;
		this.status = cachedAuth ? "AUTHENTICATED" : "WAITING_DEBIS";
		this.qrDataUri = null;                  // Base64 QR kod görseli
		this.setupUrl = "";                     // Telefondan açılacak tünel linki
		this.studentName = (typeof localStorage !== "undefined" && localStorage.getItem("deu_student_name")) || "";
		this.studentNo = (typeof localStorage !== "undefined" && localStorage.getItem("deu_student_no")) || "";
		this.isTransitioning = false;           // Başarı ekranından çıkış animasyonu bayrağı

		// Gizli klavye dinleyicisini ilklendir (logout1)
		this.initSecretLogoutListener();

		this.isTerminalPageActive = false;
		this.pingInterval = null;

		// İlk durum sorgusu ve WebSocket olay dinleyicisini ayağa kaldır
		this.fetchBridgeStatus();
		this.initWebSocketConnection();

		if (this.authenticated) {
			this.sendNotification("DEU_AUTH_COMPLETED", {
				studentName: this.studentName,
				studentNo: this.studentNo
			});
		}

		// QR kod hazır olana kadar her 2.5 saniyede bir dene (Fallback)
		this.pollInterval = setInterval(() => {
			if (!this.authenticated && !this.qrDataUri) {
				this.fetchBridgeStatus();
			}
		}, 2500);
	},

	/**
	 * Gizli klavye dinleyicisi: Ekranda hiçbir ipucu veya metin gösterilmeden,
	 * klavyeden art arda "logout1" tuşlandığında oturumu sonlandırır.
	 */
	initSecretLogoutListener () {
		let keyBuffer = "";
		let lastKeyTime = 0;

		window.addEventListener("keydown", (e) => {
			const tag = (e.target && e.target.tagName) ? e.target.tagName.toLowerCase() : "";
			if (tag === "input" || tag === "textarea") return;

			const now = Date.now();
			if (now - lastKeyTime > 3000) {
				keyBuffer = "";
			}
			lastKeyTime = now;

			if (e.key && e.key.length === 1) {
				keyBuffer += e.key.toLowerCase();
				if (keyBuffer.length > 20) {
					keyBuffer = keyBuffer.slice(-20);
				}
				if (keyBuffer.endsWith("logout1")) {
					keyBuffer = "";
					Log.info("[MMM-DEU-Auth] Gizli çıkış sinyali alındı.");
					this.performLogout();
				}
			}
		});
	},

	async performLogout () {
		try {
			// Önce sunucudaki ve telefondaki oturumu kapat; başarısızsa ayna
			// tarafını tek başına çıkış yapmış gibi göstermeyelim.
			const res = await fetch(`${this.config.bridgeUrl}/api/logout`, { method: "POST" });
			if (!res.ok) throw new Error(`HTTP ${res.status}`);

			if (typeof localStorage !== "undefined") {
				localStorage.removeItem("deu_authenticated");
				localStorage.removeItem("deu_student_name");
				localStorage.removeItem("deu_student_no");
			}
			this.authRevision = (this.authRevision || 0) + 1;
			this.cancelSuccessTransition();
			this.authenticated = false;
			this.status = "WAITING_DEBIS";
			this.sendNotification("DEU_AUTH_LOGOUT");
			this.fetchBridgeStatus();
		} catch (err) {
			Log.error("[MMM-DEU-Auth] Çıkış hatası:", err);
		}
	},

	/**
	 * 4. WEBSOCKET BAĞLANTI YÖNETİCİSİ (REAKTİF OLAY AKIŞI)
	 * Öğrenci telefonundan "Giriş Yap" butonuna bastığı an, arka plandaki Python servisi
	 * bu WebSocket üzerinden anlık sinyal fırlatır. Böylece ayna yeniden yüklenmeden
	 * anında güncellenir.
	 */
	initWebSocketConnection () {
		try {
			this.socket = new WebSocket(this.config.wsUrl);

			this.socket.onopen = () => {
				Log.info("[MMM-DEU-Auth] Köprü sunucusuyla WebSocket el sıkışması başarılı.");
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
					this.handleServerEvent(data);
				} catch (err) {
					Log.error("[MMM-DEU-Auth] JSON çözümleme hatası:", err);
				}
			};

			this.socket.onclose = () => {
				if (this.pingInterval) clearInterval(this.pingInterval);
				// Ağ kopması durumunda 4 saniye sonra otomatik yeniden bağlan (Auto-Reconnect)
				Log.warn("[MMM-DEU-Auth] WebSocket bağlantısı kapandı, 4 sn sonra tekrar denenecek...");
				setTimeout(() => this.initWebSocketConnection(), 4000);
			};

			this.socket.onerror = (err) => {
				Log.error("[MMM-DEU-Auth] WebSocket soket hatası:", err);
			};
		} catch (e) {
			Log.error("[MMM-DEU-Auth] WebSocket soketi başlatılamadı:", e);
		}
	},

	/**
	 * 5. SUNUCU OLAY İŞLEYİCİSİ (EVENT DISPATCHER)
	 * FastAPI köprüsünden gelen olaylara göre modülün durumunu günceller.
	 */
	cancelSuccessTransition () {
		clearTimeout(this.successTimer);
		this.successTimer = null;
		this.isTransitioning = false;
	},

	handleServerEvent (data) {
		if (["STATUS_INIT", "DEBIS_OK", "AUTH_SUCCESS", "AUTH_LOGOUT", "SESSION_EXPIRED"].includes(data.event)) {
			this.authRevision = (this.authRevision || 0) + 1;
			this.cancelSuccessTransition();
		}
		Log.info(`[MMM-DEU-Auth] Gelen Sunucu Olayı: ${data.event}`);

		switch (data.event) {
			case "STATUS_INIT":
				// İlk açılışta oturum zaten geçerli mi?
				this.authenticated = Boolean(data.authenticated);
				this.status = data.status;
				this.tunnelStatus = data.tunnel ? data.tunnel.status : null;
				this.studentName = data.student_name || "";
				this.studentNo = data.student_no || "";
				if (data.qr_data_uri) {
					this.qrDataUri = data.qr_data_uri;
				}
				if (data.setup_url) {
					this.setupUrl = data.setup_url;
				}
				if (data.local_setup_url) {
					this.localSetupUrl = data.local_setup_url;
				}

				if (this.authenticated) {
					if (typeof localStorage !== "undefined") {
						localStorage.setItem("deu_authenticated", "true");
						if (this.studentName) localStorage.setItem("deu_student_name", this.studentName);
						if (this.studentNo) localStorage.setItem("deu_student_no", this.studentNo);
					}
					// Oturum zaten varsa bu modül sessizce kendini gizler (Terminal sayfası hariç)
					if (!this.isTerminalPageActive) {
						this.hide(0);
					}
					this.updateDom(0);
					this.sendNotification("DEU_AUTH_COMPLETED", {
						studentName: this.studentName,
						studentNo: this.studentNo
					});
				} else {
					if (typeof localStorage !== "undefined") {
						localStorage.removeItem("deu_authenticated");
						localStorage.removeItem("deu_student_name");
						localStorage.removeItem("deu_student_no");
					}
					if (!this.qrDataUri) {
						this.fetchBridgeStatus();
					}
					this.show(0);
					this.updateDom(0);
					this.sendNotification("DEU_AUTH_LOGOUT");
				}
				break;

			case "DEBIS_OK":
				// 1. Adım (DEBİS) tamamlandı, telefon Sakai ekranına geçti
				this.status = "WAITING_SAKAI";
				this.studentName = data.student_name || "";
				this.studentNo = data.student_no || "";
				this.updateDom(400);
				break;

			case "AUTH_SUCCESS":
				// 2. Adım (Sakai) tamamlandı -> Her iki sistem de bağlandı!
				this.status = "COMPLETED";
				this.authenticated = true;
				this.studentName = data.student_name || "";
				this.studentNo = data.student_no || "";
				this.isTransitioning = true;
				this.updateDom(400);

				if (typeof localStorage !== "undefined") {
					localStorage.setItem("deu_authenticated", "true");
					if (this.studentName) localStorage.setItem("deu_student_name", this.studentName);
					if (this.studentNo) localStorage.setItem("deu_student_no", this.studentNo);
				}

				// Diğer ayna modüllerine oturumun açıldığı bildirimi
				// ANINDA yayınla: modüller veri çekmeye 2.2 sn beklemeden
				// başlar. hideDelayOnSuccess yalnızca görsel geçişi geciktirir.
				this.sendNotification("DEU_AUTH_COMPLETED", {
					studentName: this.studentName,
					studentNo: this.studentNo
				});

				// Başarı mesajını kısa süre gösterip modülü şeffafça kapat
				this.successTimer = setTimeout(() => {
					this.successTimer = null;
					this.isTransitioning = false;
					if (!this.isTerminalPageActive) this.hide(this.config.animationSpeed);
					this.updateDom(0);
				}, this.config.hideDelayOnSuccess);
				break;

			case "FORCE_REFRESH":
				// Mobil panelden gelen manuel tazeleme: tüm modüller kendi
				// kaynağını yeniden çeker (köprü tarafında önbellek sıcak).
				this.sendNotification("DEU_FORCE_REFRESH");
				break;

			case "HEALTH_SYNC":
				if (data.payload) {
					this.sendNotification("DEU_HEALTH_SYNC", data.payload);
				}
				break;

			case "SESSION_EXPIRED":
			case "AUTH_LOGOUT":
				if (typeof localStorage !== "undefined") {
					localStorage.removeItem("deu_authenticated");
					localStorage.removeItem("deu_student_name");
					localStorage.removeItem("deu_student_no");
				}
				this.authenticated = false;
				this.status = "WAITING_DEBIS";
				this.studentName = "";
				this.studentNo = "";
				this.qrDataUri = data.qr_data_uri || null;
				this.setupUrl = data.setup_url || "";
				this.isTransitioning = false;
				this.show(this.config.animationSpeed);
				this.updateDom(this.config.animationSpeed);
				this.sendNotification("DEU_AUTH_LOGOUT");
				break;

			default:
				break;
		}
	},

	/**
	 * 6. KÖPRÜ DURUM VE QR KOD SORGULAMA (REST API POLLING FALLBACK)
	 */
	async fetchBridgeStatus () {
		const revision = this.authRevision || 0;
		try {
			const res = await fetch(`${this.config.bridgeUrl}/api/status`);
			if (!res.ok) return;
			const data = await res.json();
			// A newer WebSocket event takes precedence over this earlier REST request.
			if (revision !== (this.authRevision || 0)) return;
			if (!data.authenticated) this.cancelSuccessTransition();

			this.authenticated = Boolean(data.authenticated);
			this.status = data.status;
			this.tunnelStatus = data.tunnel ? data.tunnel.status : null;
			this.qrDataUri = data.qr_data_uri;
			this.setupUrl = data.setup_url;
			this.localSetupUrl = data.local_setup_url || "";
			this.studentName = data.student_name || "";
			this.studentNo = data.student_no || "";

			if (this.authenticated && !this.isTransitioning) {
				if (typeof localStorage !== "undefined") {
					localStorage.setItem("deu_authenticated", "true");
					if (this.studentName) localStorage.setItem("deu_student_name", this.studentName);
					if (this.studentNo) localStorage.setItem("deu_student_no", this.studentNo);
				}
				if (!this.isTerminalPageActive) {
					this.hide(0);
				}
				this.updateDom(0);
				this.sendNotification("DEU_AUTH_COMPLETED", {
					studentName: this.studentName,
					studentNo: this.studentNo
				});
			} else if (!this.authenticated) {
				if (typeof localStorage !== "undefined") {
					localStorage.removeItem("deu_authenticated");
				}
				this.show(600);
				this.updateDom(600);
				this.sendNotification("DEU_AUTH_LOGOUT");
			}
		} catch (err) {
			Log.debug("[MMM-DEU-Auth] Köprü sunucusundan durum sorgulanamadı:", err);
		}
	},

	notificationReceived (notification, payload, sender) {
		if (notification === "ALL_MODULES_STARTED") {
			if (this.authenticated) {
				this.sendNotification("DEU_AUTH_COMPLETED", {
					studentName: this.studentName,
					studentNo: this.studentNo
				});
			}
		} else if (notification === "DEU_PAGE_CHANGED") {
			const isConnectPage = Boolean(payload && payload.pageId === "connect");
			if (isConnectPage) {
				if (!this.qrDataUri || !this.setupUrl) {
					this.fetchBridgeStatus();
				}
				if (!this.isTerminalPageActive || this.hidden) {
					this.isTerminalPageActive = true;
					this.show(0, () => {}, { force: true });
					this.updateDom(0);
				}
			} else if (this.authenticated && (this.isTerminalPageActive || !this.hidden)) {
				this.isTerminalPageActive = false;
				this.hide(0, () => {}, { force: true });
				this.updateDom(0);
			}
		}
	},

	escapeHtml (v) {
		return String(v == null ? "" : v)
			.replace(/&/g, "&amp;")
			.replace(/</g, "&lt;")
			.replace(/>/g, "&gt;")
			.replace(/"/g, "&quot;");
	},

	/**
	 * 7. DOM OLUŞTURUCU (RENDER METODU)
	 * MagicMirror çekirdek CSS sınıflarını (.bright, .dimmed, .light, .small vb.)
	 * kullanarak sıfır arka planla saf ayna görüntüsü üretir.
	 */
	getDom () {
		const wrapper = document.createElement("div");
		wrapper.className = "deu-auth-container";

		// SON SAYFA: ORTADA BÜYÜK QR KONTROL TERMİNALİ
		if (this.authenticated && this.isTerminalPageActive) {
			const cleanUrl = this.setupUrl || "";
			const localUrl = (this.localSetupUrl && this.localSetupUrl !== cleanUrl) ? this.localSetupUrl : "";
			wrapper.innerHTML = `
				<div class="deu-terminal-card">
					<div class="deu-terminal-header">
						<span class="deu-terminal-badge"><i class="fa fa-qrcode" style="margin-right: 6px;"></i> KONTROL TERMİNALİ</span>
						<span class="deu-terminal-status"><span class="deu-pulse-dot"></span> AKTİF OTURUM BAĞLI</span>
					</div>

					<div class="deu-terminal-content">
						<div class="deu-terminal-qr">
							${this.qrDataUri 
								? `<img src="${this.qrDataUri}" alt="Kontrol QR Kodu" class="deu-qr-graphic-lg" />` 
								: '<div class="dimmed small">QR Kod Hazırlanıyor...</div>'
							}
						</div>

						<div class="deu-terminal-info">
							<div class="deu-terminal-student bright medium">
								<i class="fa fa-user-circle" style="margin-right: 6px;"></i> ${this.escapeHtml(this.studentName || "Öğrenci")}
							</div>
							<div class="deu-terminal-student-no dimmed small">
								${this.studentNo ? `Öğrenci No: ${this.escapeHtml(this.studentNo)}` : "DEÜ Öğrenci Oturumu"}
							</div>
							<div class="deu-terminal-desc normal small">
								Telefonunuzun kamerasıyla QR kodu taratarak ayna yönetim ve kumanda paneline anında bağlanabilirsiniz.
							</div>
							<div class="deu-terminal-url dimmed xsmall">
								<i class="fa fa-link" style="margin-right: 5px;"></i> ${this.escapeHtml(cleanUrl)}
							</div>
							${localUrl ? `<div class="deu-terminal-url dimmed xsmall"><i class="fa fa-wifi" style="margin-right: 5px;"></i> Aynı Wi-Fi: ${this.escapeHtml(localUrl)}</div>` : ""}
						</div>
					</div>
				</div>
			`;
			return wrapper;
		}

		// Oturum zaten açıksa hiçbir şey çizme (F5 anında sıfır titreme)
		if ((this.authenticated && !this.isTransitioning) || this.status === "AUTHENTICATED") {
			wrapper.style.display = "none";
			return wrapper;
		}

		// DURUM A: GİRİŞ BAŞARILI (Tamamlanma HUD Bildirimi)
		if (this.status === "COMPLETED") {
			wrapper.innerHTML = `
				<div class="header light small dimmed">DOKUZ EYLÜL ÜNİVERSİTESİ</div>
				<div class="bright medium light" style="margin-top: 8px;">
					<span style="color: var(--color-text-bright);">&#10004;</span> Oturum Doğrulandı
				</div>
				<div class="normal small light" style="margin-top: 6px;">
					Hoş Geldiniz, <span class="bright">${this.studentName || "Öğrenci"}</span>
				</div>
				<div class="dimmed xsmall" style="margin-top: 10px; letter-spacing: 1px;">
					AYNA HAZIRLANIYOR...
				</div>
			`;
			return wrapper;
		}

		// DURUM B: 1. ADIM TAMAMLANDI, SAKAI BEKLENİYOR (QR kodu kaldır, temiz onay göster)
		if (this.status === "WAITING_SAKAI") {
			wrapper.innerHTML = `
				<header class="header">DOKUZ EYLÜL ÜNİVERSİTESİ</header>
				<div class="dimmed xsmall light" style="letter-spacing: 1.5px; margin-top: 4px; text-transform: uppercase;">
					Hesap Eşleme İlerlemesi
				</div>

				<div style="margin: 20px auto 14px; text-align: center;">
					<div class="bright small light" style="margin-bottom: 8px;">
						<span style="color: var(--color-text-bright);">&#10004;</span> 1. Adım: DEBİS Bağlandı (${this.studentName || this.studentNo})
					</div>
					<div class="normal small light">
						<span class="deu-pulse-dot"></span> 2. Adım: Sakai LMS Eşleştiriliyor...
					</div>
					<div class="dimmed xsmall light" style="margin-top: 8px;">
						Telefonda Sakai onay ekranı açıldı.
					</div>
				</div>
			`;
			return wrapper;
		}

		// DURUM C: İLK KURULUM - QR KOD GÖSTERİMİ (WAITING_DEBIS)
		wrapper.innerHTML = `
			<!-- Üst Başlık (MagicMirror Standart Header) -->
			<header class="header">DOKUZ EYLÜL ÜNİVERSİTESİ</header>

			<!-- Alt Açıklama -->
			<div class="dimmed xsmall light" style="letter-spacing: 1.5px; margin-top: 4px; text-transform: uppercase;">
				Akıllı Ayna Kurulum Portalı
			</div>

			<!-- QR Kod Alanı -->
			<div class="deu-qr-wrapper">
				${this.qrDataUri 
					? `<img src="${this.qrDataUri}" alt="Kurulum QR Kodu" class="deu-qr-graphic" />` 
					: '<div class="dimmed small">QR Kod Yükleniyor...</div>'
				}
			</div>

			<!-- Adım Durumu -->
			<div class="bright small light" style="letter-spacing: 0.8px;">
				TELEFONUNUZLA QR KODU OKUTUN
			</div>

			<!-- Yardımcı Bilgi / Detay -->
			<div class="dimmed xsmall light" style="margin-top: 5px;">
				DEBİS ve Sakai hesabınızı tek dokunuşla bağlayın
			</div>

			<!-- Tünel Durum İmzası -->
			<div class="dimmed xsmall light" style="margin-top: 14px; opacity: 0.7;">
				<i class="fa ${this.tunnelStatus === "ready" ? "fa-lock" : "fa-wifi"}" style="margin-right: 4px;"></i> ${this.tunnelStatus === "ready" ? "Güvenli Tünel Aktif" : "Yerel Ağ Bağlantısı"}
			</div>
			${this.localSetupUrl ? `<div class="dimmed xsmall light" style="margin-top: 4px; font-size: 11px; opacity: 0.55;"><i class="fa fa-wifi" style="margin-right: 4px;"></i> Aynı Wi-Fi: ${this.localSetupUrl}</div>` : ""}
		`;

		return wrapper;
	}
});

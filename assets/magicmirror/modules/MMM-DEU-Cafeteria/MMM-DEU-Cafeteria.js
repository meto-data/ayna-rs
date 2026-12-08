/* global Module, Log */

/**
 * ==============================================================================
 * DOKUZ EYLÜL ÜNİVERSİTESİ - AKILLI AYNA (IoT) MODÜLÜ: MMM-DEU-Cafeteria
 * ==============================================================================
 * Proje: DEÜ Yönetim Bilişim Sistemleri (YBS) Akıllı Ayna Konsolu
 * Modül Amacı:
 *   DEÜ SKS ve DEBİS yemekhane menüsünü çeker. Hafta sonu (Cumartesi / Pazar)
 *   yemekhane kapalı olduğundan, otomatik olarak bir sonraki Pazartesi gününün
 *   menüsünü gösterir.
 *
 * Akademik & Mimari İlkeler:
 *   - %100 Modüler MagicMirror² standardı.
 *   - FastAPI bridge /api/cafeteria/menu uç noktasından beslenir.
 *   - Standart monokrom tipografi, yemek ikonları ve kalori/ücret göstergesi.
 * ==============================================================================
 */

Module.register("MMM-DEU-Cafeteria", {
	defaults: {
		bridgeUrl: "http://127.0.0.1:5050",
		updateInterval: 2 * 60 * 1000 // 2 dakikada bir kontrol et
	},

	getStyles () {
		return ["MMM-DEU-Cafeteria.css"];
	},

	start () {
		Log.info(`[MMM-DEU-Cafeteria] Modül başlatıldı.`);
		this.authenticated = (typeof localStorage !== "undefined" && localStorage.getItem("deu_authenticated") === "true");
		this.menuData = null;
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
		this.sendSocketNotification("FETCH_CAFETERIA_MENU", {
			bridgeUrl: this.config.bridgeUrl
		});
	},

	socketNotificationReceived (notification, payload) {
		if (notification === "CAFETERIA_MENU_DATA") {
			if (payload && payload.authenticated === false) {
				if (!this.authenticated && !this.loaded && this.menuData === null) return;
				this.authenticated = false;
				this.loaded = false;
				this.menuData = null;
				this._lastDataSig = null;
				this.updateDom(0);
				return;
			}
			if (payload && payload.success) {
				const sig = JSON.stringify(payload);
				if (this.loaded && this._lastDataSig === sig) return;
				this._lastDataSig = sig;
				this.authenticated = true;
				this.menuData = payload;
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
			if (this.authenticated && (!this.loaded || !this.menuData)) {
				this.getData();
			}
		} else if (notification === "DEU_AUTH_LOGOUT") {
			this.authenticated = false;
			this.loaded = false;
			this.menuData = null;
			this._lastDataSig = null;
			this.updateDom(0);
		}
	},

	getDom () {
		const wrapper = document.createElement("div");
		wrapper.className = "deu-cafeteria-box";

		if (!this.authenticated) {
			wrapper.style.display = "none";
			return wrapper;
		}

		if (!this.loaded || !this.menuData) {
			wrapper.innerHTML = `<div class="deu-caf-loading"><div class="deu-shimmer"><div class="deu-shimmer-line" style="width:75%"></div><div class="deu-shimmer-line" style="width:55%"></div><div class="deu-shimmer-line" style="width:64%"></div><div class="deu-shimmer-line" style="width:38%"></div></div></div>`;
			return wrapper;
		}

		const d = this.menuData;
		const header = document.createElement("div");
		header.className = "deu-caf-header";
		header.innerHTML = `
			<div class="deu-caf-header-top">
				<i class="fa fa-utensils deu-caf-icon"></i>
				<span class="deu-caf-title">YEMEKHANE MENÜSÜ</span>
			</div>
			<div class="deu-caf-subtitle dimmed xsmall">
				<span>${d.day_name} (${d.date})</span>
				${d.is_weekend ? `<span class="deu-caf-weekend-tag">• ${d.note}</span>` : ""}
			</div>
		`;
		wrapper.appendChild(header);

		if (d.dishes && d.dishes.length > 0) {
			const list = document.createElement("div");
			list.className = "deu-caf-list";

			d.dishes.forEach((dish) => {
				const item = document.createElement("div");
				item.className = "deu-caf-item";

				const iconClass = dish.icon || "fa-solid fa-utensils";
				item.innerHTML = `
					<i class="${iconClass} deu-caf-dish-icon"></i>
					<span class="deu-caf-dish-name bright">${dish.name}</span>
				`;
				list.appendChild(item);
			});
			wrapper.appendChild(list);

			// Alt Bilgi (Sadece Kalori)
			if (d.calories) {
				const footer = document.createElement("div");
				footer.className = "deu-caf-footer dimmed xsmall";
				footer.innerHTML = `<span>Toplam: ${d.calories}</span>`;
				wrapper.appendChild(footer);
			}
		} else {
			const emptyBox = document.createElement("div");
			emptyBox.className = "deu-caf-empty dimmed xsmall";
			emptyBox.innerText = d.note || "Haftanın yemeği henüz belli değil...";
			wrapper.appendChild(emptyBox);
		}

		return wrapper;
	}
});

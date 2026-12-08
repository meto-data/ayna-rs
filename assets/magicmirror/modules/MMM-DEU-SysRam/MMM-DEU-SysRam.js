/* global Module, Log */

Module.register("MMM-DEU-SysRam", {
	defaults: {
		bridgeUrl: "http://127.0.0.1:5050",
		updateInterval: 5000
	},

	getStyles () {
		return ["MMM-DEU-SysRam.css"];
	},

	start () {
		Log.info("[MMM-DEU-SysRam] Modül başlatıldı.");
		this.telemetry = null;
		this.isConnectActive = false;
		this.authenticated = (typeof localStorage !== "undefined" && localStorage.getItem("deu_authenticated") === "true");
		this.retryTimer = null;

		setTimeout(() => {
			if (!this.authenticated || this.isConnectActive) {
				this.fetchTelemetry();
			}
		}, 600);

		this.timer = setInterval(() => {
			if (!this.authenticated || this.isConnectActive) {
				this.fetchTelemetry();
			}
		}, this.config.updateInterval);
	},

	notificationReceived (notification, payload) {
		if (notification === "DEU_PAGE_CHANGED") {
			const active = Boolean(payload && payload.pageId === "connect");
			this.isConnectActive = active;
			if (active && !this.telemetry) {
				this.fetchTelemetry();
			}
		} else if (notification === "DEU_AUTH_COMPLETED" || notification === "AUTH_SUCCESS") {
			this.authenticated = true;
		} else if (notification === "DEU_AUTH_LOGOUT") {
			this.authenticated = false;
			this.fetchTelemetry();
		}
	},

	async fetchTelemetry () {
		try {
			const res = await fetch(`${this.config.bridgeUrl}/api/system/telemetry`, { cache: "no-store" });
			if (!res.ok) return;
			const data = await res.json();
			const sig = JSON.stringify(data);
			if (this._lastTelemetrySig === sig) return;
			this._lastTelemetrySig = sig;
			this.telemetry = data;
			this.sendNotification("DEU_SYSTEM_TELEMETRY", data);
			this.updateDom(0);
			if (data && data.speed && data.speed.probing && !this.retryTimer) {
				this.retryTimer = setTimeout(() => {
					this.retryTimer = null;
					if (!this.authenticated || this.isConnectActive) {
						this.fetchTelemetry();
					}
				}, 1300);
			}
		} catch (e) {}
	},

	formatMemMb (mb) {
		const n = Number(mb);
		if (!isFinite(n) || n <= 0) return "--";
		if (n >= 1024) return `${(n / 1024).toFixed(1)} GB`;
		return `${Math.round(n)} MB`;
	},

	escapeHtml (v) {
		return String(v == null ? "" : v)
			.replace(/&/g, "&amp;")
			.replace(/</g, "&lt;")
			.replace(/>/g, "&gt;")
			.replace(/"/g, "&quot;");
	},

	getDom () {
		const wrapper = document.createElement("div");
		wrapper.className = "deu-sysram-box";

		const t = this.telemetry;
		if (!t || !t.ok || !t.ram) {
			wrapper.innerHTML = `
				<div class="deu-sysram-header dimmed xsmall">
					<i class="fa fa-microchip deu-sysram-icon"></i>
					<span>AYNA BELLEĞİ</span>
				</div>
				<div class="deu-sysram-main">
					<span class="deu-sysram-val bright">-- MB</span>
				</div>
				<div class="deu-sysram-sub dimmed xsmall">
					<span>Bellek ölçülüyor…</span>
				</div>
			`;
			return wrapper;
		}

		const r = t.ram;
		const mirrorMb = Number(r.mirror_mb || 0);
		const pct = Math.max(0, Math.min(100, Number(r.percent || 0)));
		const hero = mirrorMb > 0 ? this.formatMemMb(mirrorMb) : this.formatMemMb(r.used_mb);
		const sysText = `Sistem ${this.formatMemMb(r.used_mb)} / ${this.formatMemMb(r.total_mb)} (%${pct})`;

		const parts = [];
		if (Number(r.backend_mb || 0) > 0) parts.push(`Backend ${r.backend_mb} MB`);
		if (Number(r.kiosk_mb || 0) > 0) parts.push(`Kiosk ${r.kiosk_mb} MB`);
		if (Number(r.tunnel_mb || 0) > 0) parts.push(`Tünel ${r.tunnel_mb} MB`);
		const subLine = parts.length > 0 ? parts.join(" • ") : "Süreç belleği aktif";

		wrapper.innerHTML = `
			<div class="deu-sysram-header dimmed xsmall">
				<i class="fa fa-microchip deu-sysram-icon"></i>
				<span>AYNA BELLEĞİ</span>
			</div>
			<div class="deu-sysram-main">
				<span class="deu-sysram-val bright">${this.escapeHtml(hero)}</span>
				<span class="deu-sysram-sys dimmed">· ${this.escapeHtml(sysText)}</span>
			</div>
			<div class="deu-sysram-bar"><div class="deu-sysram-bar-fill" style="width: ${pct}%;"></div></div>
			<div class="deu-sysram-sub dimmed xsmall">
				<span>${this.escapeHtml(subLine)}</span>
			</div>
		`;
		return wrapper;
	}
});

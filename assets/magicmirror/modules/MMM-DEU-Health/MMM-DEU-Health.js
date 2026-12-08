/* global Module, Log */

/**
 * DEÜ Akıllı Ayna Modülü: MMM-DEU-Health
 * Tüm harici ve yerel veri kaynaklarının (DEBİS, OBS, Sakai, DEYSİS, Mail,
 * İİBF, DEÜ RSS, Sınavlar, Hava, Tünel, DHT22) canlı erişilebilirlik ve
 * oturum durumunu QR / Kontrol Terminali ekranında kompakt bir şerit olarak gösterir.
 */
Module.register("MMM-DEU-Health", {
	defaults: {
		updateInterval: 60000
	},

	getStyles () {
		return ["MMM-DEU-Health.css"];
	},

	start () {
		Log.info("[MMM-DEU-Health] Modül başlatıldı.");
		this.healthData = null;
		this._lastDataSig = null;

		setTimeout(() => {
			this.getData();
		}, 1200);

		this.timer = setInterval(() => {
			this.getData();
		}, this.config.updateInterval);
	},

	getData () {
		this.sendSocketNotification("FETCH_HEALTH_DATA", {});
	},

	applyPayload (payload) {
		if (!payload || !Array.isArray(payload.sources)) return;
		const sig = JSON.stringify({
			overall: payload.overall,
			counts: payload.counts,
			sources: payload.sources.map((s) => [s.id, s.status, s.latency_ms, s.serving_stale_cache, s.error_kind])
		});
		if (this._lastDataSig === sig) return;
		this._lastDataSig = sig;
		this.healthData = payload;
		this.updateDom(0);
	},

	socketNotificationReceived (notification, payload) {
		if (notification === "HEALTH_DATA") {
			this.applyPayload(payload);
		}
	},

	notificationReceived (notification, payload) {
		if (notification === "DEU_HEALTH_SYNC") {
			this.applyPayload(payload);
		} else if (notification === "DEU_FORCE_REFRESH" || notification === "DEU_AUTH_COMPLETED" || notification === "DEU_AUTH_LOGOUT") {
			this.getData();
		}
	},

	esc (v) {
		return String(v == null ? "" : v)
			.replace(/&/g, "&amp;")
			.replace(/</g, "&lt;")
			.replace(/>/g, "&gt;")
			.replace(/"/g, "&quot;")
			.replace(/'/g, "&#39;");
	},

	statusMeta (st) {
		switch (st) {
			case "UP": return { cls: "st-up", label: "AKTİF" };
			case "DEGRADED": return { cls: "st-degraded", label: "YAVAŞ/ÖNB." };
			case "AUTH_EXPIRED": return { cls: "st-auth", label: "OTURUM" };
			case "DOWN": return { cls: "st-down", label: "KAPALI" };
			case "DISABLED": return { cls: "st-disabled", label: "FİLTRELİ" };
			default: return { cls: "st-standby", label: "HAZIR" };
		}
	},

	getDom () {
		const wrapper = document.createElement("div");
		wrapper.className = "deu-health-strip";

		const d = this.healthData;
		if (!d || !Array.isArray(d.sources) || d.sources.length === 0) {
			wrapper.style.display = "none";
			return wrapper;
		}

		const c = d.counts || {};
		const issues = (c.down || 0) + (c.auth_expired || 0) + (c.degraded || 0);
		const summaryCls = issues === 0 ? "is-ok" : ((c.down || 0) + (c.auth_expired || 0) > 0 ? "is-down" : "is-warn");
		const summaryText = issues === 0
			? `${c.up || 0} AKTİF`
			: `${issues} SORUNLU`;

		// Kendi başına ayrıca gösterilen yerel sensör/sysinfo dışındaki servis kaynaklarını öne çıkar
		const shown = d.sources.filter((s) => s.id !== "sensor_gpio" && s.id !== "sysinfo_net");

		const chipsHtml = shown.map((s) => {
			const meta = this.statusMeta(s.status);
			const detail = s.status === "UP" && typeof s.latency_ms === "number"
				? `${s.latency_ms}ms`
				: (s.serving_stale_cache ? "ÖNB." : meta.label);
			return `
				<span class="deu-health-chip ${meta.cls}" title="${this.esc(s.name)}: ${this.esc(s.error_message || meta.label)}">
					<span class="deu-health-dot"></span>
					<span class="deu-health-name">${this.esc(s.short_name || s.name)}</span>
					<span class="deu-health-meta">${this.esc(detail)}</span>
				</span>
			`;
		}).join("");

		wrapper.innerHTML = `
			<div class="deu-health-head">
				<span class="deu-health-title"><i class="fa fa-heart-pulse"></i> VERİ KAYNAKLARI</span>
				<span class="deu-health-summary ${summaryCls}">${this.esc(summaryText)}</span>
			</div>
			<div class="deu-health-grid">${chipsHtml}</div>
		`;
		return wrapper;
	}
});

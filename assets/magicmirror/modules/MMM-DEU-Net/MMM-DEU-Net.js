/* global Module, Log */

Module.register("MMM-DEU-Net", {
	defaults: {
		bridgeUrl: "http://127.0.0.1:5050"
	},

	getStyles () {
		return ["MMM-DEU-Net.css"];
	},

	start () {
		Log.info("[MMM-DEU-Net] Modül başlatıldı.");
		this.telemetry = null;

		setTimeout(() => {
			if (!this.telemetry) this.fetchFallback();
		}, 1200);
	},

	notificationReceived (notification, payload) {
		if (notification === "DEU_SYSTEM_TELEMETRY" && payload) {
			const sig = JSON.stringify(payload);
			if (this._lastTelemetrySig === sig) return;
			this._lastTelemetrySig = sig;
			this.telemetry = payload;
			this.updateDom(0);
		} else if (notification === "DEU_PAGE_CHANGED" && payload && payload.pageId === "connect") {
			if (!this.telemetry) this.fetchFallback();
		}
	},

	async fetchFallback () {
		try {
			const res = await fetch(`${this.config.bridgeUrl}/api/system/telemetry`, { cache: "no-store" });
			if (!res.ok) return;
			const nextData = await res.json();
			const sig = JSON.stringify(nextData);
			if (this._lastTelemetrySig === sig) return;
			this._lastTelemetrySig = sig;
			this.telemetry = nextData;
			this.updateDom(0);
		} catch (e) {}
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
		wrapper.className = "deu-net-box";

		const t = this.telemetry;
		if (!t || !t.ok || !t.network) {
			wrapper.innerHTML = `
				<div class="deu-net-header dimmed xsmall">
					<i class="fa fa-wifi deu-net-icon"></i>
					<span>AĞ & İNTERNET HIZI</span>
				</div>
				<div class="deu-net-main">
					<span class="deu-net-speed bright">-- Mbps</span>
				</div>
				<div class="deu-net-sub dimmed xsmall">
					<span>Ağ ve hız ölçülüyor…</span>
				</div>
			`;
			return wrapper;
		}

		const net = t.network || {};
		const spd = t.speed || {};
		const netIcon = net.kind === "Kablolu" ? "fa-plug" : "fa-wifi";
		const netLabel = net.connected
			? `${net.kind ? net.kind + ": " : ""}${net.name || net.interface || "Bağlı"}`
			: "Bağlantı Yok";

		let speedText = "Ölçülüyor…";
		if (!net.connected) {
			speedText = "Çevrimdışı";
		} else if (spd.download_mbps != null) {
			speedText = `${Number(spd.download_mbps).toFixed(1)} Mbps`;
		} else if (!spd.probing) {
			speedText = net.link_mbps != null ? `${Math.round(net.link_mbps)} Mbps` : "-- Mbps";
		}

		const subParts = [];
		if (net.local_ip) subParts.push(net.local_ip);
		if (net.interface) subParts.push(net.interface);
		if (net.signal_dbm != null) subParts.push(`${net.signal_dbm} dBm`);
		if (spd.latency_ms != null) subParts.push(`${spd.latency_ms} ms`);
		if (net.link_mbps != null) subParts.push(`Hat ${Math.round(net.link_mbps)} Mbps`);
		if (net.edge_region) subParts.push(net.edge_region);
		const subLine = subParts.length > 0 ? subParts.join(" • ") : "Çevrimdışı";

		wrapper.innerHTML = `
			<div class="deu-net-header dimmed xsmall">
				<i class="fa ${netIcon} deu-net-icon"></i>
				<span>AĞ & İNTERNET HIZI</span>
			</div>
			<div class="deu-net-main">
				<span class="deu-net-ssid normal">${this.escapeHtml(netLabel)}</span>
				<span class="deu-net-sep dimmed">•</span>
				<span class="deu-net-speed bright">${this.escapeHtml(speedText)}</span>
			</div>
			<div class="deu-net-sub dimmed xsmall">
				<span>${this.escapeHtml(subLine)}</span>
			</div>
		`;
		return wrapper;
	}
});

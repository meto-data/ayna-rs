const NodeHelper = require("node_helper");
const http = require("http");

module.exports = NodeHelper.create({
	start () {
		console.log("[MMM-DEU-Commute] Node helper başlatıldı.");
	},

	socketNotificationReceived (notification, payload) {
		if (notification === "FETCH_COMMUTE_STATUS") {
			this.fetchStatus(payload.bridgeUrl || "http://127.0.0.1:5050");
		}
	},

	fetchStatus (bridgeUrl) {
		const url = `${bridgeUrl}/api/commute/status`;
		http.get(url, (res) => {
			let data = "";
			res.on("data", (chunk) => { data += chunk; });
			res.on("end", () => {
				try {
					const json = JSON.parse(data);
					this.sendSocketNotification("COMMUTE_STATUS_DATA", json);
				} catch (e) {
					console.error("[MMM-DEU-Commute] JSON ayrıştırma hatası:", e);
				}
			});
		}).on("error", (err) => {
			console.error("[MMM-DEU-Commute] Köprü bağlantı hatası:", err.message);
		});
	}
});

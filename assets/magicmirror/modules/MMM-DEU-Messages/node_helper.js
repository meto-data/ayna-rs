const NodeHelper = require("node_helper");
const http = require("http");

module.exports = NodeHelper.create({
	start () {
		console.log("[MMM-DEU-Messages] Node helper başlatıldı.");
	},

	socketNotificationReceived (notification, payload) {
		if (notification === "FETCH_MESSAGES_DATA") {
			this.fetchMessages(payload.bridgeUrl || "http://127.0.0.1:5050");
		}
	},

	fetchMessages (bridgeUrl) {
		const url = `${bridgeUrl}/api/sakai/assignments`;
		http.get(url, (res) => {
			let data = "";
			res.on("data", (chunk) => { data += chunk; });
			res.on("end", () => {
				try {
					const json = JSON.parse(data);
					this.sendSocketNotification("MESSAGES_DATA", json);
				} catch (e) {
					console.error("[MMM-DEU-Messages] JSON ayrıştırma hatası:", e);
				}
			});
		}).on("error", (err) => {
			console.error("[MMM-DEU-Messages] Köprü bağlantı hatası:", err.message);
		});
	}
});

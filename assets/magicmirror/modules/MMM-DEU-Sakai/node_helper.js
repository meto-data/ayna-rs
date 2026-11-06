const NodeHelper = require("node_helper");
const http = require("http");

module.exports = NodeHelper.create({
	start () {
		console.log("[MMM-DEU-Sakai] Node helper başlatıldı.");
	},

	socketNotificationReceived (notification, payload) {
		if (notification === "FETCH_SAKAI_ASSIGNMENTS") {
			this.fetchAssignments(payload.bridgeUrl || "http://127.0.0.1:5050");
		}
	},

	fetchAssignments (bridgeUrl) {
		const url = `${bridgeUrl}/api/sakai/assignments?limit=5`;
		http.get(url, (res) => {
			let data = "";
			res.on("data", (chunk) => { data += chunk; });
			res.on("end", () => {
				try {
					const json = JSON.parse(data);
					this.sendSocketNotification("SAKAI_ASSIGNMENTS_DATA", json);
				} catch (e) {
					console.error("[MMM-DEU-Sakai] JSON ayrıştırma hatası:", e);
				}
			});
		}).on("error", (err) => {
			console.error("[MMM-DEU-Sakai] Köprü bağlantı hatası:", err.message);
		});
	}
});

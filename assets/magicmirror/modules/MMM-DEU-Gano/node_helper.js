const NodeHelper = require("node_helper");
const http = require("http");

module.exports = NodeHelper.create({
	start () {
		console.log("[MMM-DEU-Gano] Node helper başlatıldı.");
	},

	socketNotificationReceived (notification, payload) {
		console.log("[MMM-DEU-Gano] socketNotificationReceived:", notification);
		if (notification === "FETCH_ACADEMIC_DATA") {
			this.fetchAcademic(payload.bridgeUrl || "http://127.0.0.1:5050");
		}
	},

	fetchAcademic (bridgeUrl) {
		const url = `${bridgeUrl}/api/debis/academic`;
		console.log("[MMM-DEU-Gano] Fetching from:", url);
		http.get(url, (res) => {
			let data = "";
			res.on("data", (chunk) => { data += chunk; });
			res.on("end", () => {
				try {
					const json = JSON.parse(data);
					console.log("[MMM-DEU-Gano] Received academic data, success:", json.success);
					this.sendSocketNotification("ACADEMIC_DATA", json);
				} catch (e) {
					console.error("[MMM-DEU-Gano] JSON ayrıştırma hatası:", e);
				}
			});
		}).on("error", (err) => {
			console.error("[MMM-DEU-Gano] Köprü bağlantı hatası:", err.message);
		});
	}
});

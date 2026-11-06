const NodeHelper = require("node_helper");
const http = require("http");

module.exports = NodeHelper.create({
	start () {
		console.log("[MMM-DEU-Grades] Node helper başlatıldı.");
	},

	socketNotificationReceived (notification, payload) {
		if (notification === "FETCH_GRADES_DATA") {
			this.fetchGrades(payload.bridgeUrl || "http://127.0.0.1:5050");
		}
	},

	fetchGrades (bridgeUrl) {
		const url = `${bridgeUrl}/api/debis/academic`;
		http.get(url, (res) => {
			let data = "";
			res.on("data", (chunk) => { data += chunk; });
			res.on("end", () => {
				try {
					const json = JSON.parse(data);
					this.sendSocketNotification("GRADES_DATA", json);
				} catch (e) {
					console.error("[MMM-DEU-Grades] JSON ayrıştırma hatası:", e);
				}
			});
		}).on("error", (err) => {
			console.error("[MMM-DEU-Grades] Köprü bağlantı hatası:", err.message);
		});
	}
});

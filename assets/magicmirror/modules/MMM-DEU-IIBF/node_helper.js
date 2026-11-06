const NodeHelper = require("node_helper");
const http = require("http");

module.exports = NodeHelper.create({
	start () {
		console.log("[MMM-DEU-IIBF] Node helper başlatıldı.");
	},

	socketNotificationReceived (notification, payload) {
		if (notification === "FETCH_IIBF_NEWS") {
			this.fetchNews(payload.bridgeUrl || "http://127.0.0.1:5050", payload.limit || 3);
		}
	},

	fetchNews (bridgeUrl, limit) {
		const url = `${bridgeUrl}/api/iibf/news?limit=${limit}`;
		http.get(url, (res) => {
			let data = "";
			res.on("data", (chunk) => { data += chunk; });
			res.on("end", () => {
				try {
					const json = JSON.parse(data);
					this.sendSocketNotification("IIBF_NEWS_DATA", json);
				} catch (e) {
					console.error("[MMM-DEU-IIBF] JSON ayrıştırma hatası:", e);
				}
			});
		}).on("error", (err) => {
			console.error("[MMM-DEU-IIBF] Köprü bağlantı hatası:", err.message);
		});
	}
});

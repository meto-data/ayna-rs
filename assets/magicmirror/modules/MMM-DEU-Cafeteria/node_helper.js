const NodeHelper = require("node_helper");
const http = require("http");

module.exports = NodeHelper.create({
	start () {
		console.log("[MMM-DEU-Cafeteria] Node helper başlatıldı.");
	},

	socketNotificationReceived (notification, payload) {
		if (notification === "FETCH_CAFETERIA_MENU") {
			this.fetchMenu(payload.bridgeUrl || "http://127.0.0.1:5050");
		}
	},

	fetchMenu (bridgeUrl) {
		const url = `${bridgeUrl}/api/cafeteria/menu`;
		http.get(url, (res) => {
			let data = "";
			res.on("data", (chunk) => { data += chunk; });
			res.on("end", () => {
				try {
					const json = JSON.parse(data);
					this.sendSocketNotification("CAFETERIA_MENU_DATA", json);
				} catch (e) {
					console.error("[MMM-DEU-Cafeteria] JSON ayrıştırma hatası:", e);
				}
			});
		}).on("error", (err) => {
			console.error("[MMM-DEU-Cafeteria] Köprü bağlantı hatası:", err.message);
		});
	}
});

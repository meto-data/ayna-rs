/**
 * MMM-DEU-Exams Node Helper
 * Köprü sunucusundan (/api/exams) sınav takvimini arka planda çeker.
 */

const NodeHelper = require("node_helper");
const http = require("http");

module.exports = NodeHelper.create({
	start () {
		this.fetchTimer = null;
		this.config = { bridgeUrl: "http://127.0.0.1:5050", updateInterval: 600000 };
	},

	socketNotificationReceived (notification, payload) {
		if (notification === "CONFIG") {
			this.config = payload || this.config;
			this.fetchExams(false);
			if (!this.fetchTimer) {
				const interval = (this.config && this.config.updateInterval) || 600000;
				this.fetchTimer = setInterval(() => this.fetchExams(false), interval);
			}
		} else if (notification === "REFRESH_EXAMS") {
			this.fetchExams(Boolean(payload && payload.force));
		}
	},

	fetchExams (force) {
		const bridgeUrl = (this.config && this.config.bridgeUrl) || "http://127.0.0.1:5050";
		const endpoint = `${bridgeUrl}/api/exams${force ? "?refresh=true" : ""}`;

		http.get(endpoint, (res) => {
			let data = "";
			res.on("data", (chunk) => { data += chunk; });
			res.on("end", () => {
				try {
					this.sendSocketNotification("DEU_EXAMS_DATA", JSON.parse(data));
				} catch (err) {
					console.error("[MMM-DEU-Exams] JSON parse hatası:", err.message);
				}
			});
		}).on("error", (err) => {
			console.error("[MMM-DEU-Exams] Köprü sunucusuna erişilemedi:", err.message);
		});
	}
});

/* MagicMirror² Configuration - Dokuz Eylül University IoT Smart Mirror */

let config = {
	address: "0.0.0.0",
	port: 8080,
	basePath: "/",
	ipWhitelist: [], // Yerel ağdaki tüm cihazlardan erişime izin ver
	useHttps: false,
	language: "tr",
	locale: "tr-TR",
	logLevel: ["INFO", "LOG", "WARN", "ERROR"],
	timeFormat: 24,
	units: "metric",

	modules: [
		{
			module: "alert"
		},
		{
			module: "clock",
			position: "top_left",
			config: {
				timeFormat: 24,
				displaySeconds: false,
				showDate: true,
				showTime: true,
				dateFormat: "DD.MM.YYYY"
			}
		},
		{
			module: "MMM-DEU-Cafeteria",
			position: "top_left",
			config: {
				bridgeUrl: "http://127.0.0.1:5050",
				updateInterval: 120000
			}
		},
		{
			module: "MMM-DEU-Commute",
			position: "top_right",
			config: {
				bridgeUrl: "http://127.0.0.1:5050",
				updateInterval: 120000,
				showOnlyWhenActive: false
			}
		},
		{
			module: "MMM-DEU-Sakai",
			position: "top_right",
			config: {
				bridgeUrl: "http://127.0.0.1:5050",
				updateInterval: 20000,
				maxAssignments: 4,
				showTodayCourses: true,
				showAttendance: true,
				showMessages: false
			}
		},
		{
			module: "MMM-DEU-Mail",
			position: "top_right",
			config: {
				updateInterval: 20000,
				maxMails: 3,
				showUnreadBadge: true
			}
		},
		{
			module: "MMM-DEU-Schedule",
			position: "top_right",
			config: {
				bridgeUrl: "http://127.0.0.1:5050",
				updateInterval: 3600000,
				maxCoursesPerDay: 5,
				showInstructor: true,
				showLocation: true,
				highlightToday: true
			}
		},
		{
			module: "MMM-DEU-IIBF",
			position: "top_left",
			config: {
				bridgeUrl: "http://127.0.0.1:5050",
				updateInterval: 180000,
				maxItems: 5
			}
		},

		{
			module: "MMM-DEU-Messages",
			position: "top_left",
			config: {
				bridgeUrl: "http://127.0.0.1:5050",
				updateInterval: 120000,
				maxMessages: 4
			}
		},
		{
			module: "MMM-DEU-Sensor",
			position: "bottom_left",
			config: {
				bridgeUrl: "http://127.0.0.1:5050",
				updateInterval: 120000
			}
		},
		{
			module: "MMM-DEU-SysRam",
			position: "bottom_left",
			config: {
				bridgeUrl: "http://127.0.0.1:5050",
				updateInterval: 5000
			}
		},
		{
			module: "MMM-DEU-Net",
			position: "bottom_right",
			config: {
				bridgeUrl: "http://127.0.0.1:5050"
			}
		},
		{
			module: "MMM-DEU-Gano",
			position: "bottom_right",
			config: {
				bridgeUrl: "http://127.0.0.1:5050",
				updateInterval: 120000
			}
		},
		{
			module: "MMM-DEU-Grades",
			position: "top_right",
			config: {
				bridgeUrl: "http://127.0.0.1:5050",
				updateInterval: 120000
			}
		},
		{
			module: "MMM-DEU-Exams",
			position: "middle_center",
			config: {
				bridgeUrl: "http://127.0.0.1:5050",
				updateInterval: 3600000,
				maxExams: 8
			}
		},
		{
			module: "MMM-DEU-Auth",
			position: "middle_center",
			config: {
				bridgeUrl: "http://127.0.0.1:5050",
				wsUrl: "ws://127.0.0.1:5050/ws"
			}
		},
		{
			module: "MMM-DEU-Health",
			position: "middle_center",
			config: {
				updateInterval: 60000
			}
		},
		{
			module: "MMM-DEU-Navigation",
			position: "bottom_bar",
			config: {
				animationSpeed: 500,
				fixedModules: ["clock", "MMM-DEU-Navigation", "alert", "MMM-DEU-Commute"],
				pages: [
					{
						id: "dashboard",
						name: "GÜNLÜK BAKIŞ",
						subtitle: "Ödevler, Günün Dersleri, Duyurular, Yemekhane & Fakülte",
						modules: ["MMM-DEU-Commute", "MMM-DEU-Messages", "MMM-DEU-Sakai", "MMM-DEU-Cafeteria", "MMM-DEU-IIBF", "MMM-DEU-Mail", "MMM-DEU-Sensor", "MMM-DEU-Gano"]
					},
					{
						id: "schedule",
						name: "HAFTALIK DERS PROGRAMI",
						subtitle: "5 Günlük DEBİS Çizelgesi & Derslik Bilgileri",
						modules: ["MMM-DEU-Commute", "MMM-DEU-Schedule", "MMM-DEU-Sensor", "MMM-DEU-Gano"]
					},
					{
						id: "grades",
						name: "AKADEMİK NOTLAR",
						subtitle: "DEBİS Not Dökümü & GNO",
						modules: ["MMM-DEU-Commute", "MMM-DEU-Grades", "MMM-DEU-Sensor", "MMM-DEU-Gano"]
					},
					{
						id: "exams",
						name: "SINAV TAKVİMİ",
						subtitle: "Yaklaşan Sınavlar, Salon Dağılımı & Gözetmenler",
						modules: ["MMM-DEU-Commute", "MMM-DEU-Exams", "MMM-DEU-Sensor"],
						// Yalnızca sınav verisi varsa görünür
						requires: "exams"
					},
					{
						id: "connect",
						name: "KONTROL TERMİNALİ",
						subtitle: "Öğrenci Oturumu & Telefon Bağlantı QR Kodu",
						modules: ["MMM-DEU-Auth", "MMM-DEU-Health", "MMM-DEU-SysRam", "MMM-DEU-Sensor", "MMM-DEU-Net"]
					}
				]
			}
		}
	]
};

/*************** DO NOT EDIT THE LINE BELOW ***************/
if (typeof module !== "undefined") { module.exports = config; }

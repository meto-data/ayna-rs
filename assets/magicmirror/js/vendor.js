const vendor = {
	"moment.js": "vendor/moment/min/moment-with-locales.js",
	"moment-timezone.js": "vendor/moment-timezone/builds/moment-timezone-with-data.js",
	"weather-icons.css": "vendor/weathericons/css/weather-icons.css",
	"weather-icons-wind.css": "vendor/weathericons/css/weather-icons-wind.css",
	"font-awesome.css": "css/font-awesome.css",
	"nunjucks.js": "vendor/nunjucks/browser/nunjucks.min.js",
	"suncalc.js": "js/suncalc-global.mjs",
	"croner.js": "vendor/croner/dist/croner.umd.js"
};

globalThis.vendor = vendor;

if (typeof module !== "undefined") {
	module.exports = vendor;
}

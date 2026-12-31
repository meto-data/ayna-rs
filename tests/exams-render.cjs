const assert = require('node:assert/strict');
const path = require('node:path');
const fs = require('node:fs');
const vm = require('node:vm');

let view;
const file = path.join(__dirname,'../assets/magicmirror/modules/MMM-DEU-Exams/MMM-DEU-Exams.js');
vm.runInNewContext(fs.readFileSync(file,'utf8'), {
	Module: { register(_, module) {view = module;} },
	document: {createElement() {return {style:{}};}}
});
view.config = view.defaults;
view.sendNotification = view.updateDom = () => {};
const render = (exam) => {
	view.socketNotificationReceived('DEU_EXAMS_DATA', {
		authenticated:true, success:true, personal:true, available:true,
		exams:[{name:'Test',rooms:[{name:'WRONG_ROOM'}],...exam}]
	});
	return view.getDom().innerHTML;
};
const html = render({main_room:'A<2',seat:'4-5'});
assert.match(html, /A&lt;2/);
assert.match(html, /4\. sıra · 5\. koltuk/);
assert.doesNotMatch(html,/WRONG_ROOM/);
assert.match(render({main_room:'C',seat:'12'}),/Sıra 12/);
assert.match(render({main_room:''}),/henüz açıklanmadı/);
view.socketNotificationReceived('DEU_EXAMS_DATA',{success:false,authenticated:true});
assert.equal(view.getDom().style.display,'none');

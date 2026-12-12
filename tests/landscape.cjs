const {test} = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");

test("Landscape stops sleeping, resumes once and respects visibility", () => {
  const dir = "assets/magicmirror/modules/MMM-DEU-Navigation";
  let navigation, sleeping = false, onVisibility;
  const timers = new Map(), frames = new Map();
  const schedule = map => callback => { map.set(callback, callback); return callback; };
  const step = map => { const cb = map.keys().next().value; map.delete(cb); cb(500); };
  const context = new Proxy({}, {get: (_, name) => name === "createLinearGradient" ?
    () => ({addColorStop(){}}) : () => {}});
  const canvas = {getBoundingClientRect:()=>({width:1920,height:180}),getContext:()=>context};
  const document = {
    hidden:false, getElementById:()=>canvas,
    body:{classList:{contains: name=>name==="mirror-sleeping" && sleeping}},
    addEventListener:(_,cb)=>{onVisibility=cb;}
  };
  vm.runInNewContext(fs.readFileSync(dir+"/MMM-DEU-Navigation.js","utf8"),{
    Module:{register:(_,m)=>{navigation=m;}},window:{addEventListener(){}}, document,
    requestAnimationFrame:schedule(frames),cancelAnimationFrame:id=>frames.delete(id),
    setTimeout:schedule(timers),clearTimeout:id=>timers.delete(id)
  });
  navigation.initLandscapeCanvas();
  step(frames);
  assert.equal(timers.size,1);
  sleeping=true;
  navigation.syncLandscape();
  assert.equal(timers.size+frames.size,0);
  sleeping=false;
  navigation.syncLandscape();
  navigation.syncLandscape();
  assert.equal(frames.size,1);
  document.hidden=true;
  onVisibility();
  assert.equal(frames.size+timers.size,0);
  document.hidden=false;
  onVisibility();
  step(frames);
  step(timers);
  assert.equal(frames.size,1);
});

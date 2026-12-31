const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const path=require('node:path');
test('all seven enrolled courses and published marks are rendered',()=>{
 let mod;
 vm.runInNewContext(fs.readFileSync(path.join(__dirname,'../assets/magicmirror/modules/MMM-DEU-Grades/MMM-DEU-Grades.js'),'utf8'),{Module:{register:(_,m)=>mod=m},document:{createElement:()=>({style:{}})}});
 const courses=Array.from({length:7},(_,i)=>({code:`TEST ${i}`,title:`Course ${i}`,durum:'Alıyor',harf_notu:'-',arasinav:i===2?'92':'-'}));
 const html=mod.getDom.call({authenticated:true,loaded:true,academicData:{current_courses:courses,gno:3.7,akts:81,kredi:65}}).innerHTML;
 assert.ok(html.includes('(7 DERS)'));
 assert.ok(html.includes('>92</span>'));
 assert.ok(!html.includes('Muaf • AA'));
 for(const c of courses)assert.ok(html.includes(c.code));
});

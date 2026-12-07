//! Konstruksi template JS eksekutor (fase 4 rewrite Rust).
//!
//! Semua string di sini VERBATIM dari `BrowserActivity.kt` — disalin
//! karakter per karakter dari literal Kotlin (`"""..."""` atau
//! `"..." +` concatenation). Satu-satunya yang berubah: interpolasi
//! Kotlin `$var` diganti token `__SENZ_<NAMA>__` yang disubstitusi
//! [`str::replace`] dengan nilai yang sama (teks sudah dikutip lewat
//! [`crate::executor::json_quote`] bila Kotlin mengutipnya).
//!
//! Verifikasi (aturan BLOB 34): tiap template diekstrak + dicek
//! `node --check` oleh tes `dump_templates_*` di bawah (menulis ke
//! `std::env::temp_dir()/executor-js/`), dan dibandingkan byte-per-byte
//! dengan literal Kotlin asal oleh skrip verifikasi fase 4.
//!
//! Catatan: `pageSnapshotJs` Kotlin memakai `.trimIndent()` — indentasi
//! 8 spasi literal sudah dihapus di sini, seperti hasil trimIndent.

use crate::executor::json_quote;

/// Substitusi satu token; panik bila token tidak ada (menangkap
/// kesalahan salin template saat tes, bukan saat jalan di HP — semua
/// token dicek tes `semua_token_tersubstitusi`).
fn sub(template: &str, token: &str, value: &str) -> String {
    debug_assert!(
        template.contains(token),
        "token {} tidak ada di template",
        token
    );
    template.replace(token, value)
}

// ================= Snapshot halaman =================

/// `pageSnapshotJs()` (v0.1.52): snapshot halaman Claude —
/// `url § judul § lagi ngetik § kena limit § jam reset § teks awal §
/// teks akhir § link chat § jumlah link § sidebar § bahasa UI`.
/// Hasil `.trimIndent()` Kotlin sudah diterapkan (tanpa indent).
pub fn page_snapshot_js() -> String {
    r##"(function(){try{
var txt=document.body?document.body.innerText:'';
var clean=function(s){return (s||'').replace(/["\\§|]/g,' ').replace(/\s+/g,' ').trim();};
var full=clean(txt);
var head=full.substring(0,4000);
var tail=full.substring(Math.max(0,full.length-1500));
var stop=!!(document.querySelector('button[aria-label*="Stop"]')||document.querySelector('button[aria-label*="Berhenti"]'));
var low=txt.toLowerCase();
var lim=txt.indexOf('5-hour message limit')>=0||low.indexOf('out of free messages')>=0||low.indexOf('kehabisan pesan gratis')>=0||low.indexOf('penggunaan gratis')>=0;
var m=txt.match(/resets at ([0-9:]+ [AP]M)/)||txt.match(/returns? at ([0-9:]+ [AP]M)/)||txt.match(/until ([0-9:]+ [AP]M)/)||txt.match(/pukul ([0-9]{1,2}\.[0-9]{2})/);
var reset=m?m[1]:'';
var u='';try{u=location.origin+location.pathname;}catch(e){}
var raw=document.querySelectorAll('a[href*="/chat/"]');
var seenCount=raw.length;
var links=[];var seen={};
for(var i=0;i<raw.length&&links.length<20;i++){
var h=raw[i].getAttribute('href')||'';
var mm=h.match(/\/chat\/([A-Za-z0-9-]+)/);
if(!mm) continue;
if(seen[mm[1]]) continue;seen[mm[1]]=1;
var t=clean(raw[i].innerText||'').replace(/[\^~]/g,' ');
if(!t) continue;
links.push(t+'^'+location.origin+'/chat/'+mm[1]);
}
var sbBtns=[...document.querySelectorAll('button')].filter(function(b){return b.offsetParent!==null;});
var sbClicked='';
var sbMatch=function(want){for(var a=0;a<want.length;a++){for(var b=0;b<sbBtns.length;b++){var l=(sbBtns[b].getAttribute('aria-label')||'').trim().toLowerCase();if(l===want[a]){sbBtns[b].click();return want[a];}}}return '';};
var sbOpen=['toggle sidebar','open sidebar','buka sidebar','alih sidebar','buka bilah sisi','open navigation menu','buka menu navigasi'];
var sbClose=['close sidebar','tutup sidebar','tutup bilah sisi'];
if(links.length===0&&!window.__senzSbDone&&!window.__senzSbTried){
sbClicked=sbMatch(sbOpen);
if(!sbClicked){for(var k=0;k<sbBtns.length;k++){var al=(sbBtns[k].getAttribute('aria-label')||'').toLowerCase();if(al.indexOf('sidebar')>=0||al.indexOf('bilah')>=0){sbBtns[k].click();sbClicked='fallback:'+al;break;}}}
if(sbClicked)window.__senzSbTried=true;
}else if(links.length>0&&window.__senzSbTried){
sbMatch(sbClose);window.__senzSbTried=false;
}
if(links.length>0){window.__senzSbChats=links.join('~');window.__senzSbDone=true;}
var linksField=links.length>0?links.join('~'):(window.__senzSbChats||'');
var uiLang=(txt.indexOf('Chat baru')>=0||txt.indexOf('Kirim pesan')>=0||low.indexOf('kehabisan pesan gratis')>=0)?'id':'en';
return [u,clean(document.title),stop?'1':'0',lim?'1':'0',reset,head,tail,linksField,String(seenCount),sbClicked,uiLang].join('§');
}catch(e){return '§§0§0§§§§§§§';}})()"##.to_string()
}

// ================= Prompt API =================

/// `runPromptProject` (v0.1.40, v0.1.80 D2): cek sidebar sudah terbuka
/// (nama Project kelihatan -> `"open"`), atau klik toggle sidebar.
/// `want` = nama Project mentah (dikutip di sini, seperti Kotlin).
pub fn prompt_project_js(want: &str) -> String {
    let t = r##"(function(){var want=__SENZ_WANT__.toLowerCase();function vis(e){if(e.offsetParent===null)return false;var r=e.getBoundingClientRect();if(r.width<=0||r.height<=0||r.bottom<=0||r.right<=0||r.top>=window.innerHeight||r.left>=window.innerWidth)return false;var cs=getComputedStyle(e);return cs.visibility!=='hidden'&&cs.display!=='none'&&parseFloat(cs.opacity)>0;}var els=[...document.querySelectorAll('a,button,[role="link"],[role="button"],[role="menuitem"],li')].filter(function(e){return vis(e);});for(var i=0;i<els.length;i++){var t=(els[i].textContent||'').trim().toLowerCase();if(t===want||t==='projects'||t==='proyek'){return 'open';}}var open=['toggle sidebar','open sidebar','buka sidebar','alih sidebar','buka bilah sisi','open navigation menu','buka menu navigasi'];var bs=[...document.querySelectorAll('button,[role="button"]')].filter(function(b){return vis(b);});for(var j=0;j<open.length;j++){for(var k=0;k<bs.length;k++){var l=(bs[k].getAttribute('aria-label')||'').trim().toLowerCase();if(l===open[j]){bs[k].click();return '1';}}}for(var m=0;m<bs.length;m++){var al=(bs[m].getAttribute('aria-label')||'').toLowerCase();if(al.indexOf('sidebar')>=0||al.indexOf('bilah')>=0){bs[m].click();return '1';}}return '0';})()"##;
    sub(t, "__SENZ_WANT__", &json_quote(want))
}

/// `runPromptPickProject`: klik nama Project (cocok persis dulu, lalu
/// mengandung, maks 80 karakter).
pub fn prompt_pick_project_js(want: &str) -> String {
    let t = r##"(function(){var want=__SENZ_WANT__.toLowerCase();var els=[...document.querySelectorAll('a,button,[role="link"],[role="button"],[role="menuitem"],li')].filter(function(e){return e.offsetParent!==null;});for(var i=0;i<els.length;i++){var t=(els[i].textContent||'').trim();if(t.toLowerCase()===want){els[i].click();return t;}}for(var j=0;j<els.length;j++){var u=(els[j].textContent||'').trim();if(u.toLowerCase().indexOf(want)>=0&&u.length<80){els[j].click();return u;}}return '';})()"##;
    sub(t, "__SENZ_WANT__", &json_quote(want))
}

/// `waitPromptProjectUrl` (v0.1.70): baca URL LIVE via JS (navigasi
/// sidebar Claude itu SPA — `currentUrl` Kotlin bisa basi).
pub fn prompt_project_url_js() -> String {
    r##"(function(){return location.href;})()"##.to_string()
}

/// `runPromptDiagnose`: `"1|1|label,label"` = composer ada | tombol
/// kirim ada | aria-label tombol form.
pub fn prompt_diagnose_js() -> String {
    r##"(function(){var c=document.querySelector('div.ProseMirror[contenteditable="true"]')||document.querySelector('div[contenteditable="true"]');var s=document.querySelector('button[aria-label="Send message"]')||document.querySelector('button[aria-label="Kirim pesan"]');var btns=[];var root=c?c.closest('form'):null;if(root){var bs=root.querySelectorAll('button');for(var i=0;i<bs.length;i++){var l=bs[i].getAttribute('aria-label');if(l)btns.push(l);}}return (c?'1':'0')+'|'+(s?'1':'0')+'|'+btns.join(',');})()"##.to_string()
}

/// `clickAttachMenuItem` (v0.1.70, tap beneran v0.1.80): pusat rect item
/// menu "Upload from device" / "Unggah dari perangkat" yang terlihat
/// (`"x|y|TAG|label"`, exact didahulukan, yang terdalam menang).
pub fn prompt_attach_menu_item_js() -> String {
    r##"(function(){function vis(b){if(b.offsetParent===null)return false;var r=b.getBoundingClientRect();if(r.width<=0||r.height<=0||r.bottom<=0||r.right<=0||r.top>=window.innerHeight||r.left>=window.innerWidth)return false;var cs=getComputedStyle(b);return cs.visibility!=='hidden'&&cs.display!=='none'&&parseFloat(cs.opacity)>0;}var labels=['upload from device','unggah dari perangkat'];var els=[...document.querySelectorAll('button,[role="menuitem"],[role="button"],li')].filter(function(e){return !e.disabled;});var hit=null,hitLabel='',hitExact=false;for(var i=0;i<els.length;i++){if(!vis(els[i]))continue;var t=(els[i].textContent||'').trim().toLowerCase();for(var k=0;k<labels.length;k++){var exact=(t===labels[k]);var cont=!exact&&(t.indexOf(labels[k])>=0&&t.length<60);if(exact||cont){if(!hit||exact||!hitExact){hit=els[i];hitLabel=labels[k];hitExact=exact;}}}}if(hit){var r=hit.getBoundingClientRect();return (r.left+r.width/2)+'|'+(r.top+r.height/2)+'|'+hit.tagName+'|'+hitLabel;}return '';})()"##.to_string()
}

/// `clickAttachButton` (v0.1.80): pusat rect tombol attach yang terlihat
/// (`"x|y|label"`), cari aria-label persis dulu lalu regex.
pub fn prompt_attach_button_js() -> String {
    r##"(function(){function vis(b){if(b.offsetParent===null)return false;var r=b.getBoundingClientRect();if(r.width<=0||r.height<=0||r.bottom<=0||r.right<=0||r.top>=window.innerHeight||r.left>=window.innerWidth)return false;var cs=getComputedStyle(b);return cs.visibility!=='hidden'&&cs.display!=='none'&&parseFloat(cs.opacity)>0;}var labels=['Add files','Attach files','Upload files','Add content','Attach','Lampirkan','Tambah file','Lampirkan file','Unggah file'];for(var k=0;k<labels.length;k++){var b=document.querySelector('button[aria-label="'+labels[k]+'"]');if(b&&vis(b)){var r=b.getBoundingClientRect();return (r.left+r.width/2)+'|'+(r.top+r.height/2)+'|'+labels[k];}}var bs=document.querySelectorAll('button');for(var i=0;i<bs.length;i++){var l=bs[i].getAttribute('aria-label')||'';if(/attach|add file|upload|lampir|unggah/i.test(l)&&vis(bs[i])){var r2=bs[i].getBoundingClientRect();return (r2.left+r2.width/2)+'|'+(r2.top+r2.height/2)+'|'+l;}}return '';})()"##.to_string()
}

/// `runPromptCheckAttached`: nama file lampiran yang muncul di teks
/// area composer (dipisah `,`). `names_json` = `JSONArray(nama).toString()`.
pub fn prompt_check_attached_js(names_json: &str) -> String {
    let t = r##"(function(){var root=document.querySelector('div.ProseMirror[contenteditable="true"]');var area=root?root.closest('form'):document.body;var t=(area.innerText||'');var names=__SENZ_NAMES__;var found=[];for(var i=0;i<names.length;i++){if(t.indexOf(names[i])>=0)found.push(names[i]);}return found.join(',');})()"##;
    sub(t, "__SENZ_NAMES__", names_json)
}

/// `runPromptFill` (v0.1.61 + v0.1.67 OPT-1): isi teks prompt ke kolom
/// chat ProseMirror — kolom dibersihkan dulu, isi lama yang berbeda
/// ditolak jujur (`"0|other|..."`), fallback textContent + InputEvent
/// ber-data + isi ulang tertunda 300 ms.
pub fn prompt_fill_js(text: &str) -> String {
    let t = r##"(function(){var c=document.querySelector('div.ProseMirror[contenteditable="true"]')||document.querySelector('div[contenteditable="true"]');if(!c)return '0|nocomposer';var want=__SENZ_TEXT__;var norm=function(s){return (s||'').replace(/\s+/g,' ').trim();};var cur=(c.innerText||'');if(norm(cur).length>0&&norm(cur)!==norm(want))return '0|other|'+norm(cur).replace(/\|/g,' ').slice(0,80);c.focus();if(norm(cur).length>0){try{document.execCommand('selectAll',false,null);document.execCommand('delete',false,null);}catch(e){}if(norm(c.innerText||'').length>0){c.textContent='';try{c.dispatchEvent(new InputEvent('input',{bubbles:true,cancelable:true,inputType:'deleteContent'}));}catch(e2){}c.dispatchEvent(new Event('input',{bubbles:true}));}if(norm(c.innerText||'').length>0)return '0|clearfail|'+norm(c.innerText||'').replace(/\|/g,' ').slice(0,80);}var ok=false;try{ok=document.execCommand('insertText',false,want);}catch(e){}if(!ok||norm(c.innerText||'')!==norm(want)){c.textContent=want;try{c.dispatchEvent(new InputEvent('input',{bubbles:true,cancelable:true,inputType:'insertText',data:want}));}catch(e2){}c.dispatchEvent(new Event('input',{bubbles:true}));try{c.dispatchEvent(new Event('change',{bubbles:true}));}catch(e3){}try{setTimeout(function(){if(norm(c.innerText||'')!==norm(want)){c.textContent=want;try{c.dispatchEvent(new InputEvent('input',{bubbles:true,cancelable:true,inputType:'insertText',data:want}));}catch(e4){}c.dispatchEvent(new Event('input',{bubbles:true}));}},300);}catch(e5){}}return '1|filled';})()"##;
    sub(t, "__SENZ_TEXT__", &json_quote(text))
}

/// `runPromptFillVerify` (v0.1.67 OPT-1): innerText (normalisasi) HARUS
/// sama persis dengan teks + tombol Send ada dan tidak disabled.
pub fn prompt_fill_verify_js(text: &str) -> String {
    let t = r##"(function(){var c=document.querySelector('div.ProseMirror[contenteditable="true"]')||document.querySelector('div[contenteditable="true"]');if(!c)return '0|nocomposer';var want=__SENZ_TEXT__;var norm=function(s){return (s||'').replace(/\s+/g,' ').trim();};var cur=norm(c.innerText||'');if(cur!==norm(want))return '0|mismatch|'+cur.replace(/\|/g,' ').slice(0,80);var b=document.querySelector('button[aria-label="Send message"]')||document.querySelector('button[aria-label="Kirim pesan"]');if(!b)return '0|nosend';if(b.disabled)return '0|senddisabled';return '1|ok';})()"##;
    sub(t, "__SENZ_TEXT__", &json_quote(text))
}

/// `runPromptSend` (v0.1.67 OPT-2): klik kirim + tangkap sidik jari
/// SEBELUM klik (kemunculan teks di body + jumlah user-turn).
pub fn prompt_send_js(text: &str) -> String {
    let t = r##"(function(){var b=document.querySelector('button[aria-label="Send message"]')||document.querySelector('button[aria-label="Kirim pesan"]');if(!b){var s=document.querySelector('button[aria-label*="Stop"]')||document.querySelector('button[aria-label*="Berhenti"]');return s?'responding':'0';}if(b.disabled)return 'disabled';var body=document.body?document.body.innerText:'';var occ=body.split(__SENZ_TEXT__).length-1;var turns=document.querySelectorAll('[data-testid="user-message"]').length;b.click();return '1|'+occ+'|'+turns;})()"##;
    sub(t, "__SENZ_TEXT__", &json_quote(text))
}

/// `runPromptVerifySend` (v0.1.61 + v0.1.67 OPT-2): terkirim hanya bila
/// kolom kosong DAN sidik jari BERTAMBAH dari baseline DAN (tombol Stop
/// ada ATAU teks terlihat sebagai pesan user).
pub fn prompt_verify_send_js(text: &str, occ_before: i64, turns_before: i64) -> String {
    let t = r##"(function(){var c=document.querySelector('div.ProseMirror[contenteditable="true"]')||document.querySelector('div[contenteditable="true"]');var empty=!c||(c.innerText||'').trim()==='';if(!empty)return '0|incomposer';var stop=!!(document.querySelector('button[aria-label*="Stop"]')||document.querySelector('button[aria-label*="Berhenti"]'));var body=document.body?document.body.innerText:'';var occ=body.split(__SENZ_TEXT__).length-1;var turns=document.querySelectorAll('[data-testid="user-message"]').length;var grew=(occ>__SENZ_OCC__)||(turns>__SENZ_TURNS__);var seen=occ>0;return (grew&&(stop||seen))?'1|ok':'0|unverified';})()"##;
    let t = sub(t, "__SENZ_TEXT__", &json_quote(text));
    let t = sub(&t, "__SENZ_OCC__", &occ_before.to_string());
    sub(&t, "__SENZ_TURNS__", &turns_before.to_string())
}

// ================= TTS API =================

/// `runTtsDiagnose` (v0.1.41): `"ta|run|dl|model|speaker|create|
/// taLabels|btnLabels|path|hrs"` — kenali halaman AI Studio.
pub fn tts_diagnose_js() -> String {
    r##"(function(){var tas=[...document.querySelectorAll('textarea,[contenteditable],input,[role="textbox"]')].filter(function(t){return t.offsetParent!==null;});var taLabels=tas.map(function(t){return (t.getAttribute('aria-label')||t.getAttribute('placeholder')||'textarea').replace(/[|,]/g,' ');});var run=0,dl=0,model='';var bs=[...document.querySelectorAll('button')].filter(function(b){return b.offsetParent!==null;});var btnLabels=[];for(var i=0;i<bs.length;i++){var l=(bs[i].getAttribute('aria-label')||'').trim();var tx=(bs[i].textContent||'').trim();if(l)btnLabels.push(l.replace(/[|,]/g,' '));else if(tx&&tx.length<40)btnLabels.push(tx.replace(/[|,]/g,' '));if(!run&&(l==='Run'||l==='Jalankan'||tx==='Run'||tx==='Jalankan'))run=1;if(!dl&&(l==='Download'||l==='Unduh'||tx==='Download'||tx==='Unduh'))dl=1;if(!model&&/gemini/i.test(tx))model=tx.replace(/[|,]/g,' ').slice(0,60);}var bodyTxt=document.body?document.body.innerText||'':'';var speaker=bodyTxt.indexOf('Speaker 1')>=0?'1':'0';var createEl=0;var cands=[...document.querySelectorAll('button,[role="button"],a,div')].filter(function(e){return e.offsetParent!==null;});for(var ci=0;ci<cands.length;ci++){var ct=(cands[ci].textContent||'').trim();if(ct==='Create new dialog'||ct==='Buat dialog baru'){createEl=1;break;}}var create=(bodyTxt.indexOf('Create new dialog')>=0||bodyTxt.indexOf('Buat dialog baru')>=0||createEl===1)?'1':'0';var hrs=0;try{var rb=document.querySelector('button[aria-label="Toggle run settings panel"]');if(rb&&rb.offsetParent!==null)hrs=1;else{for(var k=0;k<bs.length;k++){var al=(bs[k].getAttribute('aria-label')||'').toLowerCase();if(al.indexOf('run settings')>=0||al.indexOf('pengaturan run')>=0){hrs=1;break;}}}}catch(e){}return tas.length+'|'+run+'|'+dl+'|'+model+'|'+speaker+'|'+create+'|'+taLabels.join(',')+'|'+btnLabels.join(',')+'|'+location.pathname+'|'+hrs;})()"##.to_string()
}

/// `runTtsModelFlow` (v0.1.41, Playground lama): klik tombol Run settings.
pub fn tts_model_flow_js() -> String {
    r##"(function(){var b=document.querySelector('button[aria-label="Toggle run settings panel"]');if(!b){var bs=[...document.querySelectorAll('button')];for(var i=0;i<bs.length;i++){var l=(bs[i].getAttribute('aria-label')||'').toLowerCase();if(l.indexOf('run settings')>=0||l.indexOf('pengaturan run')>=0){b=bs[i];break;}}}if(!b)return '0';b.click();return '1';})()"##.to_string()
}

/// `runTtsPickModelCard`: klik kartu model aktif (nama/id model, atau
/// pola `gemini-[0-9]`); `active_model` mentah (dikutip di sini).
pub fn tts_pick_model_card_js(active_model: &str) -> String {
    let t = r##"(function(){var want=__SENZ_WANT__;var els=[...document.querySelectorAll('*')].filter(function(e){return e.offsetParent!==null&&e.children.length===0;});var best=null,bestLen=1e9;for(var i=0;i<els.length;i++){var t=(els[i].textContent||'').trim();if(!t)continue;var hit=(want&&t.toLowerCase().indexOf(want.toLowerCase())>=0)||/gemini-[0-9]/i.test(t);if(hit&&t.length<bestLen){best=els[i];bestLen=t.length;}}if(!best)return '0';best.click();return best.textContent.trim().slice(0,60);})()"##;
    sub(t, "__SENZ_WANT__", &json_quote(active_model))
}

/// `runTtsPickModelEntry`: tab Starred dulu, lalu klik entri model TTS
/// (default "Gemini 3.8 Flash Lite TTS"); `want` mentah.
pub fn tts_pick_model_entry_js(want: &str) -> String {
    let t = r##"(function(){var want=__SENZ_WANT__.toLowerCase();var tabs=[...document.querySelectorAll('button')].filter(function(b){return b.offsetParent!==null;});for(var i=0;i<tabs.length;i++){var tt=(tabs[i].textContent||'').trim();if(tt==='Starred'||tt==='Berbintang'){tabs[i].click();break;}}var els=[...document.querySelectorAll('*')].filter(function(e){return e.offsetParent!==null&&e.children.length===0;});var best=null,bestLen=1e9;for(var j=0;j<els.length;j++){var t=(els[j].textContent||'').trim();if(t.toLowerCase().indexOf(want)>=0&&t.length<bestLen){best=els[j];bestLen=t.length;}}if(!best)return '0';best.click();return best.textContent.trim().slice(0,60);})()"##;
    sub(t, "__SENZ_WANT__", &json_quote(want))
}

/// Probe auto-open v0.1.87 (BACA SAJA, tanpa klik): panel Run settings
/// kebuka + id model aktif di kartunya. Balik `'closed'` (teks
/// "Run settings" tidak ada di halaman) atau `'open|<id>'` (id model
/// dari kartu panel, mis. `gemini-3.8-flash-lite-tts`; kosong bila
/// tidak ketemu). Dipakai verifikasi langkah B (tap tombol Run
/// settings) dan langkah D (tap entri model lalu buka lagi panel).
pub fn tts_auto_open_panel_js() -> String {
    r##"(function(){var t=document.body?document.body.innerText:'';if(t.indexOf('Run settings')<0&&t.indexOf('Pengaturan run')<0)return 'closed';var m=t.match(/gemini-[0-9][a-z0-9.\-]*/i);return 'open|'+(m?m[0]:'');})()"##.to_string()
}

/// Probe auto-open v0.1.87 (BACA SAJA, tanpa klik): Model selection
/// kebuka + tab Starred terlihat. Balik `'1'`/`'0'`. Dipakai
/// verifikasi langkah C (tap kartu model di panel Run settings).
pub fn tts_auto_open_picker_js() -> String {
    r##"(function(){var t=document.body?document.body.innerText:'';var sel=t.indexOf('Model selection')>=0;var star=t.indexOf('Starred')>=0||t.indexOf('Berbintang')>=0;return (sel&&star)?'1':'0';})()"##.to_string()
}

/// `runTtsCreateDialog` (v0.1.81): pusat rect kartu "Create new dialog"
/// / "Buat dialog baru" yang terlihat (`"x|y|label"`, elemen terdalam
/// menang; fallback mengandung, yang terakhir di DOM).
pub fn tts_create_dialog_js() -> String {
    r##"(function(){var vis=function(e){var r=e.getBoundingClientRect();if(e.offsetParent===null)return false;if(r.width<=0||r.height<=0)return false;if(r.bottom<0||r.top>window.innerHeight||r.right<0||r.left>window.innerWidth)return false;var cs=getComputedStyle(e);return cs.visibility!=='hidden'&&cs.display!=='none'&&parseFloat(cs.opacity||'1')>0;};var els=[...document.querySelectorAll('button,[role="button"],a,div')].filter(vis);var best=null,bestDepth=-1;for(var i=0;i<els.length;i++){var t=(els[i].textContent||'').trim();if(t==='Create new dialog'||t==='Buat dialog baru'){var d=0;var p=els[i];while(p){d++;p=p.parentElement;}if(d>bestDepth){best=els[i];bestDepth=d;}}}if(best){var r=best.getBoundingClientRect();return (r.left+r.width/2)+'|'+(r.top+r.height/2)+'|'+(best.textContent||'').trim().slice(0,40);}var els2=els.filter(function(e){var t=(e.textContent||'').trim();return t.length<60&&(t.toLowerCase().indexOf('create new dialog')>=0||t.toLowerCase().indexOf('buat dialog baru')>=0);});if(els2.length===0)return '0';var b2=els2[els2.length-1];var r2=b2.getBoundingClientRect();return (r2.left+r2.width/2)+'|'+(r2.top+r2.height/2)+'|'+(b2.textContent||'').trim().slice(0,40);})()"##.to_string()
}

/// `runTtsDumpInventory` (v0.1.41): inventaris kolom isian + tombol + URL.
pub fn tts_dump_inventory_js() -> String {
    r##"(function(){var out=[];var els=[...document.querySelectorAll('textarea,[contenteditable],input,[role="textbox"]')];for(var i=0;i<els.length;i++){var e=els[i];out.push(e.tagName+'|'+(e.getAttribute('type')||'')+'|'+(e.getAttribute('aria-label')||e.getAttribute('placeholder')||e.getAttribute('role')||'')+'|'+(e.offsetParent!==null?'vis':'hid'));}var btns=[];var bs=[...document.querySelectorAll('button')].filter(function(b){return b.offsetParent!==null;});for(var j=0;j<bs.length;j++){var l=(bs[j].getAttribute('aria-label')||'').trim();var tx=(bs[j].textContent||'').trim();if(l)btns.push(l);else if(tx&&tx.length<40)btns.push(tx);}return out.join(';')+' ##TOMBOL## '+btns.join(',')+' ##URL## '+location.href;})()"##.to_string()
}

/// `runTtsDumpMenu`: nama item menu yang terlihat (dipisah `,`).
pub fn tts_dump_menu_js() -> String {
    r##"(function(){var items=[...document.querySelectorAll('[role="menuitem"],[role="option"],a,button,li')].filter(function(e){return e.offsetParent!==null;});var names=[];for(var i=0;i<items.length;i++){var t=(items[i].textContent||'').trim();if(t&&t.length<60)names.push(t);}return names.join(',');})()"##.to_string()
}

/// `ttsClickStyleJs` (v0.1.46 + v0.1.49): klik tombol "Style" (tiga
/// lapis: button, [role=button], elemen daun); hasil `'btn'|'role'|
/// 'leaf'|'0'`. `probe` = 11 karakter pertama format suara.
pub fn tts_click_style_js(probe: &str) -> String {
    let t = r##"(function(){var p=__SENZ_PROBE__;var vis=function(e){return e.offsetParent!==null;};var txt=function(e){return (e.textContent||'').trim();};var ok=function(t){return t==='Style'||t==='Gaya'||t.indexOf('Style')===0||t.indexOf('Gaya')===0||t.indexOf(p)>=0;};var bs=[...document.querySelectorAll('button')].filter(vis);for(var i=0;i<bs.length;i++){var t=txt(bs[i]);if(ok(t)){bs[i].click();return 'btn';}}var rs=[...document.querySelectorAll('[role="button"]')].filter(vis);for(var j=0;j<rs.length;j++){var u=txt(rs[j]);if(ok(u)){rs[j].click();return 'role';}}var els=[...document.querySelectorAll('*')].filter(function(e){return vis(e)&&e.children.length===0;});for(var k=0;k<els.length;k++){if(txt(els[k])==='Style'||txt(els[k])==='Gaya'){els[k].click();return 'leaf';}}return '0';})()"##;
    sub(t, "__SENZ_PROBE__", &json_quote(probe))
}

/// `ttsStyleButtonLabelJs`: label tombol Style saat ini (sesudah style
/// menempel, labelnya adalah teks style itu sendiri).
pub fn tts_style_button_label_js(probe: &str) -> String {
    let t = r##"(function(){var p=__SENZ_PROBE__;var els=[...document.querySelectorAll('button,[role="button"]')].filter(function(e){return e.offsetParent!==null;});for(var i=0;i<els.length;i++){var t=(els[i].textContent||'').trim();if(t==='Style'||t.indexOf('Style')===0||t.indexOf(p)>=0){return t;}}var leaf=[...document.querySelectorAll('*')].filter(function(e){return e.children.length===0&&e.offsetParent!==null&&(e.textContent||'').trim()==='Style';});if(leaf.length>0){return 'Style';}return '0';})()"##;
    sub(t, "__SENZ_PROBE__", &json_quote(probe))
}

/// `runTtsDumpButtons`: label tombol terlihat (maks 15) + path URL.
pub fn tts_dump_buttons_js() -> String {
    r##"(function(){var out=[];var bs=[...document.querySelectorAll('button,[role="button"]')].filter(function(b){return b.offsetParent!==null;});for(var i=0;i<bs.length&&i<15;i++){var t=(bs[i].textContent||'').trim().replace(/\s+/g,' ').slice(0,30);out.push(bs[i].tagName+':'+t);}return location.origin+location.pathname+' || '+out.join(' ;; ');})()"##.to_string()
}

/// `ttsStyleValueJs`: isi kotak "Describe the voice style" (`''` bila
/// tak ada).
pub fn tts_style_value_js() -> String {
    r##"(function(){var tas=[...document.querySelectorAll('textarea,[contenteditable],input,[role="textbox"]')].filter(function(t){return t.offsetParent!==null;});for(var i=0;i<tas.length;i++){var p=(tas[i].getAttribute('placeholder')||'').toLowerCase();if(p.indexOf('describe the voice style')>=0)return (tas[i].value||tas[i].textContent||'');}return '';})()"##.to_string()
}

/// `waitTtsStyleField` findJs: kolom Style ada? (`"1"` / `"0"`).
pub fn tts_style_field_find_js() -> String {
    r##"(function(){var tas=[...document.querySelectorAll('textarea,[contenteditable],input,[role="textbox"]')].filter(function(t){return t.offsetParent!==null;});for(var i=0;i<tas.length;i++){var p=(tas[i].getAttribute('placeholder')||'').toLowerCase();if(p.indexOf('describe the voice style')>=0||p.indexOf('gaya suara')>=0)return '1';}return '0';})()"##.to_string()
}

/// `ttsFillJs` (v0.1.44 + v0.1.47): isi satu kolom (voice = gaya suara,
/// script = naskah) — insertText, fallback setter + event input ber-data,
/// isi ulang tertunda 300 ms untuk voice. Balik panjang isi kolom.
pub fn tts_fill_js(role: &str, text: &str) -> String {
    let t = r##"(function(role,text){var tas=[...document.querySelectorAll('textarea,[contenteditable],input,[role="textbox"]')].filter(function(t){return t.offsetParent!==null;});var pick=null;if(role==='voice'){pick=tas.find(function(t){return (t.getAttribute('placeholder')||'').toLowerCase().indexOf('describe the voice style')>=0||(t.getAttribute('placeholder')||'').toLowerCase().indexOf('gaya suara')>=0;});if(!pick){pick=tas.find(function(t){var s=((t.getAttribute('aria-label')||'')+' '+(t.getAttribute('placeholder')||'')).toLowerCase();return s.indexOf('style')>=0||s.indexOf('voice')>=0||s.indexOf('describe')>=0||s.indexOf('tone')>=0||s.indexOf('gaya')>=0||s.indexOf('suara')>=0||s.indexOf('nada')>=0;});}}else{pick=tas.find(function(t){var s=((t.getAttribute('aria-label')||'')+' '+(t.getAttribute('placeholder')||'')).toLowerCase();return s.indexOf('text')>=0||s.indexOf('script')>=0||s.indexOf('enter')>=0||s.indexOf('speech')>=0||s.indexOf('tags')>=0;});if(!pick&&tas.length>0){pick=tas.reduce(function(a,b){return (b.offsetWidth*b.offsetHeight)>(a.offsetWidth*a.offsetHeight)?b:a;});}}if(!pick)return '0';pick.focus();try{pick.setSelectionRange(0,pick.value.length);}catch(e){}var ok=false;try{ok=document.execCommand('insertText',false,text);}catch(e){}if(role==='voice'||!ok||(pick.value||pick.textContent||'').length===0){if(pick.tagName==='TEXTAREA'){var setter=Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype,'value').set;setter.call(pick,text);}else if(pick.tagName==='INPUT'){var setter2=Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype,'value').set;setter2.call(pick,text);}else{pick.textContent=text;}try{pick.dispatchEvent(new InputEvent('input',{bubbles:true,cancelable:true,inputType:'insertText',data:text}));}catch(e){}pick.dispatchEvent(new Event('input',{bubbles:true}));try{pick.dispatchEvent(new Event('change',{bubbles:true}));}catch(e){}if(role==='voice'){try{setTimeout(function(){var tas2=[...document.querySelectorAll('textarea,[contenteditable],input,[role="textbox"]')].filter(function(t){return t.offsetParent!==null;});for(var i=0;i<tas2.length;i++){var p=(tas2[i].getAttribute('placeholder')||'').toLowerCase();if(p.indexOf('describe the voice style')>=0||p.indexOf('gaya suara')>=0){var s2=tas2[i];try{var setter2=Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype,'value').set;setter2.call(s2,text);}catch(e){try{s2.value=text;}catch(e2){}}try{s2.dispatchEvent(new Event('input',{bubbles:true}));}catch(e3){}break;}}},300);}catch(e){}}}return String((pick.value||pick.textContent||'').length);})('__SENZ_ROLE__',__SENZ_TEXT__)"##;
    let t = sub(t, "__SENZ_ROLE__", role);
    sub(&t, "__SENZ_TEXT__", &json_quote(text))
}

/// `ttsClickStyleFieldJs` (v0.1.47): KLIK kolom Style + blok semua isinya.
/// Hasil `'focus'` / `'nofocus'` / `'0'`.
pub fn tts_click_style_field_js() -> String {
    r##"(function(){var tas=[...document.querySelectorAll('textarea,[contenteditable],input,[role="textbox"]')].filter(function(t){return t.offsetParent!==null;});for(var i=0;i<tas.length;i++){var p=(tas[i].getAttribute('placeholder')||'').toLowerCase();if(p.indexOf('describe the voice style')>=0||p.indexOf('gaya suara')>=0){tas[i].click();tas[i].focus();try{tas[i].setSelectionRange(0,tas[i].value.length);}catch(e){}try{tas[i].select();}catch(e){}return document.activeElement===tas[i]?'focus':'nofocus';}}return '0';})()"##.to_string()
}

/// `ttsStyleFieldRectJs`: posisi tengah kotak Style (`"x|y"` CSS px).
pub fn tts_style_field_rect_js() -> String {
    r##"(function(){var tas=[...document.querySelectorAll('textarea,[contenteditable],input,[role="textbox"]')].filter(function(t){return t.offsetParent!==null;});for(var i=0;i<tas.length;i++){var p=(tas[i].getAttribute('placeholder')||'').toLowerCase();if(p.indexOf('describe the voice style')>=0){var r=tas[i].getBoundingClientRect();return (r.left+r.width/2)+'|'+(r.top+r.height/2);}}return '0';})()"##.to_string()
}

/// `ttsStyleFieldStateJs`: keadaan kotak Style sesudah tap —
/// `"field|active=TAG|ph"` atau `"nofield|active=…"`.
pub fn tts_style_field_state_js() -> String {
    r##"(function(){var tas=[...document.querySelectorAll('textarea,[contenteditable],input,[role="textbox"]')].filter(function(t){return t.offsetParent!==null;});var found='nofield';for(var i=0;i<tas.length;i++){var p=(tas[i].getAttribute('placeholder')||'').toLowerCase();if(p.indexOf('describe the voice style')>=0){found='field';break;}}var ae=document.activeElement;var a=ae?(ae.tagName+'|'+((ae.getAttribute('placeholder')||'').slice(0,20))):'none';return found+'|active='+a;})()"##.to_string()
}

/// `runTtsDumpStyle`: dump anatomi kolom + probe satu-tugas (`PROBE123`
/// via setter lalu baca balik dalam JS call yang sama).
pub fn tts_dump_style_js() -> String {
    r##"(function(){var tas=[...document.querySelectorAll('textarea,[contenteditable],input,[role="textbox"]')].filter(function(t){return t.offsetParent!==null;});var out=[];var ae=document.activeElement;out.push('active='+(ae?(ae.tagName+'|'+((ae.getAttribute('placeholder')||'').slice(0,30))):'none'));for(var i=0;i<tas.length&&i<8;i++){var t=tas[i];var ph=(t.getAttribute('placeholder')||'').slice(0,40);var al=(t.getAttribute('aria-label')||'').slice(0,40);var v=(t.value||t.textContent||'');out.push(t.tagName+'|ph='+ph+'|al='+al+'|len='+v.length+'|hasProbe='+(v.indexOf('Very bright')>=0)+'|dis='+t.disabled+'|ro='+t.readOnly);}var st=null;for(var j=0;j<tas.length;j++){var p=(tas[j].getAttribute('placeholder')||'').toLowerCase();if(p.indexOf('describe the voice style')>=0){st=tas[j];break;}}if(st){var setter=null;try{setter=Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype,'value').set;}catch(e){}try{if(setter){setter.call(st,'PROBE123');}else{st.value='PROBE123';}}catch(e2){}var back=(st.value||st.textContent||'');out.push('probe=set8-read'+back.length+'|eq='+(back==='PROBE123'));try{if(setter){setter.call(st,'');}else{st.value='';}}catch(e3){}}else{out.push('probe=no-field');}return out.join(' ;; ');})()"##.to_string()
}

/// `ttsCloseSpeakerSheetJs` (v0.1.51): klik tombol tutup sheet Speaker.
/// Hasil `'1'` (diklik) / `'0'` (tidak ketemu — lanjut saja).
pub fn tts_close_speaker_sheet_js() -> String {
    r##"(function(){var bs=[...document.querySelectorAll('button,[role="button"]')].filter(function(b){return b.offsetParent!==null;});for(var i=0;i<bs.length;i++){var al=(bs[i].getAttribute('aria-label')||'').toLowerCase();if(al.indexOf('close')>=0||al.indexOf('tutup')>=0){bs[i].click();return '1';}}for(var j=0;j<bs.length;j++){var t=(bs[j].textContent||'').trim();if(t==='×'||t==='✕'||t==='Close'){bs[j].click();return '1';}}return '0';})()"##.to_string()
}

/// `ttsDownloadButtonRectJs` (v0.1.69): posisi tengah tombol unduh —
/// kandidat yang paling dekat bar player, fallback `<audio>`, lalu
/// yang terakhir di DOM. Hasil `"x|y|count|dump"` atau `"0|0"`.
pub fn tts_download_button_rect_js() -> String {
    r##"(function(){var els=[...document.querySelectorAll('button,[role="button"]')].filter(function(b){return b.offsetParent!==null;});var found=[];for(var i=0;i<els.length;i++){var l=(els[i].getAttribute('aria-label')||'').trim().toLowerCase();var tx=(els[i].textContent||'').trim().toLowerCase();if(l.indexOf('download')>=0||l.indexOf('unduh')>=0||(tx.length<=30&&(tx.indexOf('download')>=0||tx.indexOf('unduh')>=0))){found.push(els[i]);}}if(found.length===0)return '0|0';var anchor=null;for(var a=0;a<els.length;a++){var al=(els[a].getAttribute('aria-label')||'').toLowerCase();var at=(els[a].textContent||'').toLowerCase();if(al.indexOf('play')>=0||al.indexOf('pause')>=0||al.indexOf('putar')>=0||al.indexOf('jeda')>=0||at.indexOf('play_arrow')>=0||at.indexOf('pause_circle')>=0){anchor=els[a];break;}}var acy=null;if(anchor){var ra=anchor.getBoundingClientRect();acy=ra.top+ra.height/2;}else{var au=document.querySelector('audio');if(au){var ru=au.getBoundingClientRect();if(ru.height>0){acy=ru.top+ru.height/2;}}}var pick=found[found.length-1];if(acy!==null){var best=1e9;for(var j=0;j<found.length;j++){var rj=found[j].getBoundingClientRect();var d=Math.abs((rj.top+rj.height/2)-acy);if(d<best){best=d;pick=found[j];}}}var dump=[];for(var k=0;k<found.length&&k<6;k++){var rk=found[k].getBoundingClientRect();var lb=((found[k].getAttribute('aria-label')||'')||(found[k].textContent||'').trim()).replace(/\s+/g,' ').replace(/\|/g,'').slice(0,20);if(lb===''){lb=found[k].tagName;}dump.push(lb+'@'+Math.round(rk.left+rk.width/2)+','+Math.round(rk.top+rk.height/2));}var pr=pick.getBoundingClientRect();return (pr.left+pr.width/2)+'|'+(pr.top+pr.height/2)+'|'+found.length+'|'+dump.join(' ;; ');})()"##.to_string()
}

/// `runTtsSpeaker` langkah 6: klik dropdown "Speaker 1".
pub fn tts_speaker_js() -> String {
    r##"(function(){var bs=[...document.querySelectorAll('button')].filter(function(b){return b.offsetParent!==null;});for(var i=0;i<bs.length;i++){var sp=(bs[i].textContent||'');if(sp.indexOf('Speaker 1')>=0||sp.indexOf('Pembicara 1')>=0){bs[i].click();return '1';}}return '0';})()"##.to_string()
}

/// `runTtsPickSpeaker` langkah 6b: klik nama voice (default "Sadaltager").
/// `want` mentah (dikutip di sini).
pub fn tts_pick_speaker_js(want: &str) -> String {
    let t = r##"(function(){var want=__SENZ_WANT__.toLowerCase();var els=[...document.querySelectorAll('*')].filter(function(e){return e.offsetParent!==null&&e.children.length===0;});for(var i=0;i<els.length;i++){var t=(els[i].textContent||'').trim();if(t.toLowerCase()===want){els[i].click();return t;}}for(var j=0;j<els.length;j++){var u=(els[j].textContent||'').trim();if(u.toLowerCase().indexOf(want)>=0&&u.length<60){els[j].click();return u;}}return '';})()"##;
    sub(t, "__SENZ_WANT__", &json_quote(want))
}

/// `runTtsRun` langkah 5: klik Run / Jalankan (`"1"` / `"disabled"` / `"0"`).
pub fn tts_run_js() -> String {
    r##"(function(){var bs=[...document.querySelectorAll('button')].filter(function(b){return b.offsetParent!==null;});for(var i=0;i<bs.length;i++){var l=(bs[i].getAttribute('aria-label')||'').trim();var tx=(bs[i].textContent||'').trim();if(l==='Run'||l==='Jalankan'||tx==='Run'||tx==='Jalankan'){if(bs[i].disabled)return 'disabled';bs[i].click();return '1';}}return '0';})()"##.to_string()
}

/// `waitTtsDone` langkah 6 (v0.1.43): `"dl|ready"` — tombol Download ADA
/// DAN `<audio>` readyState 4 + duration > 0 (syarat ketat, pelajaran
/// 20 Nov 14:13).
pub fn tts_done_js() -> String {
    r##"(function(){var dl=0,ready=0;var bs=[...document.querySelectorAll('button')].filter(function(b){return b.offsetParent!==null;});for(var i=0;i<bs.length;i++){var l=(bs[i].getAttribute('aria-label')||'').trim();var tx=(bs[i].textContent||'').trim();if(l==='Download'||l==='Unduh'||tx==='Download'||tx==='Unduh'){dl=1;break;}}var aus=document.querySelectorAll('audio');for(var j=0;j<aus.length;j++){var a=aus[j];if((a.src||a.querySelector('source'))&&a.readyState===4&&a.duration>0){ready=1;break;}}return dl+'|'+ready;})()"##.to_string()
}

/// `directRecordJs` (v0.1.84, tulis ulang dari v0.1.83): rekam langsung
/// ASINKRON — balik `'pending'` (atau `'no-audio'` / `'no-src'` sinkron).
/// (A) STABLE ELEMENT: elemen `<audio>` BARU di luar tree React SPA.
/// (D) TUNGGU METADATA: polling readyState>=1 + durasi finite tiap
/// 250 ms, timeout 10 dtk; lantai 0,5 dtk (v0.1.86 §7).
/// (B) MONITOR tiap 1 dtk. (C) GATE di onstop: verdict `'ok'` hanya
/// bila bytes>0 DAN durasi >= 0,5 dtk DAN (ended ATAU currentTime >=
/// durasi-1 ATAU wall >= durasi). `file_name` mentah (dikutip di sini).
pub fn direct_record_js(file_name: &str) -> String {
    let t = r##"(function(){
            function diag(s){try{window.SenzBlob.onBlobDiag(s,window.__senzBridgeNonce);}catch(e){}}
            function findAudio(root){
                if(!root)return null;
                if(root.tagName==='AUDIO')return root;
                var a=root.querySelector?root.querySelector('audio'):null;
                if(a)return a;
                var els=root.querySelectorAll?root.querySelectorAll('*'):null;
                if(els){for(var i=0;i<els.length;i++){var el=els[i];if(el.shadowRoot){var f=findAudio(el.shadowRoot);if(f)return f;}}}
                if(root.shadowRoot)return findAudio(root.shadowRoot);
                return null;
            }
            var spa=findAudio(document);
            if(!spa){return 'no-audio';}
            var spaSrc='';
            try{spaSrc=spa.currentSrc||spa.src||'';}catch(e){}
            var spaDur=0;
            try{spaDur=spa.duration||0;}catch(e){}
            var spaHost='';
            try{spaHost=spaSrc.split('/')[2]||'';}catch(e){}
            diag('record: elemen SPA host='+spaHost+' dur='+(isFinite(spaDur)?spaDur.toFixed(1):'NaN'));
            if(!spaSrc){return 'no-src';}
            var au=null;var stable=false;var rec=null;var dead=false;var stopped=false;var started=false;
            var dur=0;var chunks=[];var chunkBytes=0;var startWall=0;var monTimer=null;var recStarted=false;
            function failAsync(reason){
                if(dead)return;dead=true;
                if(monTimer){clearInterval(monTimer);monTimer=null;}
                try{if(rec&&rec.state!=='inactive'){rec.stop();}}catch(e){}
                try{window.SenzBlob.onBlobRecordFail(reason,window.__senzBridgeNonce);}catch(e){}
            }
            function startRec(d){
                if(dead||started)return;started=true;dur=d;recStarted=true;
                diag('record: metadata ok dur='+d.toFixed(1)+' stable='+(stable?'ya':'tidak'));
                window.__senzBlobDone=false;
                var stream=null;
                try{stream=au.captureStream?au.captureStream():(au.mozCaptureStream?au.mozCaptureStream():null);}catch(e){}
                if(!stream){failAsync('no-stream');return;}
                var mime='';
                try{if(window.MediaRecorder&&MediaRecorder.isTypeSupported('audio/webm;codecs=opus'))mime='audio/webm;codecs=opus';}catch(e){}
                try{rec=mime?new MediaRecorder(stream,{mimeType:mime}):new MediaRecorder(stream);}catch(e){failAsync('no-recorder');return;}
                startWall=Date.now();
                rec.ondataavailable=function(e){if(e.data&&e.data.size){chunks.push(e.data);chunkBytes+=e.data.size;}};
                rec.onerror=function(){failAsync('recorder-error');};
                rec.onstop=function(){
                    if(dead)return;
                    try{
                        var ct=0;try{ct=au.currentTime||0;}catch(e){}
                        var ended=false;try{ended=!!au.ended;}catch(e){}
                        var b=new Blob(chunks,{type:rec.mimeType||'audio/webm'});
                        var ok=b.size>0&&dur>=0.5&&(ended||ct>=dur-1||(Date.now()-startWall)/1000>=dur);
                        var verdict=ok?'ok':(b.size===0?'empty':'short');
                        try{window.SenzBlob.onBlobRecordDone(String(Math.round(ct*10)/10),String(Math.round(dur*10)/10),String(chunks.length),String(b.size),verdict,window.__senzBridgeNonce);}catch(e){}
                        if(!ok){return;}
                        var r=new FileReader();
                        r.onloadend=function(){if(dead)return;if(window.__senzBlobDone)return;window.__senzBlobDone=true;var s=r.result||'';var i=s.indexOf(',');window.SenzBlob.onBlobData(i>=0?s.substring(i+1):s,__SENZ_NAME_JSON__,window.__senzBridgeNonce);};
                        r.onerror=function(){try{window.SenzBlob.onBlobError('fallback: reader-error (langsung)',window.__senzBridgeNonce);}catch(e){}};
                        r.readAsDataURL(b);
                    }catch(e){try{window.SenzBlob.onBlobError('fallback: '+(e.message||e)+' (langsung)',window.__senzBridgeNonce);}catch(e2){}}
                };
                var maxMs=Math.min(300000,(dur+15)*1000);
                var stopOnce=function(){if(stopped)return;stopped=true;try{rec.stop();}catch(e){}try{au.pause();}catch(e){}};
                try{au.onended=function(){stopOnce();};}catch(e){}
                setTimeout(stopOnce,maxMs);
                monTimer=setInterval(function(){
                    if(dead||stopped){if(monTimer){clearInterval(monTimer);monTimer=null;}return;}
                    var ct=0,paused=true,ended=false,attached=false;
                    try{ct=au.currentTime||0;}catch(e){}
                    try{paused=!!au.paused;}catch(e){}
                    try{ended=!!au.ended;}catch(e){}
                    try{attached=document.contains(au);}catch(e){}
                    diag('record-monitor: t='+Math.round((Date.now()-startWall)/1000)+'s ct='+ct.toFixed(1)+' paused='+paused+' ended='+ended+' attached='+attached+' chunks='+chunks.length+' bytes='+chunkBytes);
                    if(!attached&&!stable){failAsync('spa-detached');return;}
                    if(paused&&!ended){try{var pp=au.play();if(pp&&pp.catch){pp.catch(function(){});}}catch(e){}diag('record: re-play ct='+ct.toFixed(1));}
                    if(ended){stopOnce();}
                },1000);
                try{au.currentTime=0;}catch(e){}
                var p=null;
                try{p=au.play();}catch(e){failAsync('play-denied');return;}
                if(p&&p.catch){p.catch(function(e){failAsync('play-denied');});}
                setTimeout(function(){
                    if(dead||stopped)return;
                    var ct=0,paused=true,ended=false;
                    try{ct=au.currentTime||0;}catch(e){}
                    try{paused=!!au.paused;}catch(e){}
                    try{ended=!!au.ended;}catch(e){}
                    if(ended)return;
                    if(paused||ct<=0){failAsync('not-playing');return;}
                    diag('record: main terverifikasi ct='+ct.toFixed(1));
                },3000);
                try{rec.start(1000);}catch(e){failAsync('rec-start-fail');return;}
                diag('fallback: rekam langsung durasi='+Math.ceil(dur)+' dtk');
                try{window.SenzBlob.onBlobFallbackStart(String(Math.ceil(dur)),window.__senzBridgeNonce);}catch(e){}
            }
            var waited=0;
            function metaPoll(){
                if(dead||started)return;
                var d=0,rs=0;
                try{d=au.duration||0;}catch(e){}
                try{rs=au.readyState||0;}catch(e){}
                if(isFinite(d)&&d>=0.5&&rs>=1){startRec(d);return;}
                waited+=250;
                if(waited>=10000){failAsync('metadata-timeout');return;}
                setTimeout(metaPoll,250);
            }
            try{
                var old=document.getElementById('senz-stable-audio');
                if(old){try{old.pause();}catch(e){}try{old.remove();}catch(e){}}
                var el=document.createElement('audio');
                el.id='senz-stable-audio';
                el.style.cssText='display:none;position:absolute;left:-9999px;top:0;width:1px;height:1px;';
                el.preload='auto';
                el.src=spaSrc;
                el.addEventListener('error',function(){
                    if(dead||recStarted||!stable)return;
                    diag('fallback: stable-element error, pakai elemen SPA');
                    try{el.remove();}catch(e){}
                    au=spa;stable=false;waited=0;metaPoll();
                });
                if(document.body){document.body.appendChild(el);}else{document.documentElement.appendChild(el);}
                au=el;stable=true;
                diag('record: stable-element dibuat');
            }catch(e){
                diag('fallback: rekam dari elemen SPA (stable-element gagal: '+(e.message||e)+')');
                au=spa;stable=false;
            }
            metaPoll();
            return 'pending';
        })()"##;
    sub(t, "__SENZ_NAME_JSON__", &json_quote(file_name))
}

// ================= Studio API =================

/// `studioButtonJs` (v0.1.46 tiga lapis + v0.1.66 visibilitas ketat):
/// cari tombol terlihat dari daftar label (aria-label persis ATAU teks
/// persis, tanpa peduli huruf). Mode `"click"` -> klik, balik
/// `"1|label"`; mode `"rect"` -> `"x|y|label"`; tidak ada -> `"0|"`.
/// `labels_json` = `JSONArray(label).toString()`.
pub fn studio_button_js(mode: &str, labels_json: &str, dialog_scope: bool) -> String {
    let root = if dialog_scope {
        "var root=document.querySelector('ytcp-uploads-dialog')||document;"
    } else {
        "var root=document;"
    };
    let t = r##"(function(mode,labels){__SENZ_ROOT__ function vis(b){if(b.offsetParent===null)return false;var r=b.getBoundingClientRect();if(r.width<=0||r.height<=0||r.bottom<=0||r.right<=0||r.top>=window.innerHeight||r.left>=window.innerWidth)return false;var cs=getComputedStyle(b);return cs.visibility!=='hidden'&&cs.display!=='none'&&parseFloat(cs.opacity)>0;}var bs=[...root.querySelectorAll('button,a,[role="button"],[role="menuitem"],[role="option"],[role="link"],li')].filter(function(b){return !b.disabled;});for(var k=0;k<labels.length;k++){for(var i=0;i<bs.length;i++){if(!vis(bs[i]))continue;var l=(bs[i].getAttribute('aria-label')||'').trim().toLowerCase();var tx=(bs[i].textContent||'').trim().toLowerCase();if(l===labels[k]||tx===labels[k]){if(mode==='rect'){var r=bs[i].getBoundingClientRect();return (r.left+r.width/2)+'|'+(r.top+r.height/2)+'|'+labels[k];}bs[i].click();return '1|'+labels[k];}}}return '0|';})('__SENZ_MODE__',__SENZ_LABELS__)"##;
    let t = sub(t, "__SENZ_ROOT__", root);
    let t = sub(&t, "__SENZ_MODE__", mode);
    sub(&t, "__SENZ_LABELS__", labels_json)
}

/// `studioRadioJs`: klik radio dari daftar label (teks baris mengandung
/// label). Balik `"1|label"` (tercentang), `"clicked|label"`, `"0|"`.
pub fn studio_radio_js(labels_json: &str, dialog_scope: bool) -> String {
    let root = if dialog_scope {
        "var root=document.querySelector('ytcp-uploads-dialog')||document;"
    } else {
        "var root=document;"
    };
    let t = r##"(function(labels){__SENZ_ROOT__ var els=[...root.querySelectorAll('[role="radio"],input[type="radio"],tp-yt-paper-radio-button')];for(var k=0;k<labels.length;k++){for(var i=0;i<els.length;i++){var t=(els[i].textContent||'').toLowerCase();var al=(els[i].getAttribute('aria-label')||'').toLowerCase();if(t.indexOf(labels[k])>=0||al.indexOf(labels[k])>=0){els[i].click();var on=els[i].getAttribute('aria-checked')==='true'||els[i].checked===true;return (on?'1|':'clicked|')+labels[k];}}}var rows=[...root.querySelectorAll('label,div,span')].filter(function(e){return e.offsetParent!==null;});for(var k2=0;k2<labels.length;k2++){for(var j=0;j<rows.length;j++){var tx=(rows[j].textContent||'').trim().toLowerCase();if(tx===labels[k2]||tx.indexOf(labels[k2])===0){var r=rows[j].querySelector('[role="radio"],input[type="radio"],tp-yt-paper-radio-button');if(r){r.click();var on2=r.getAttribute('aria-checked')==='true'||r.checked===true;return (on2?'1|':'clicked|')+labels[k2];}rows[j].click();return 'clicked|'+labels[k2];}}}return '0|';})(__SENZ_LABELS__)"##;
    let t = sub(t, "__SENZ_ROOT__", root);
    sub(&t, "__SENZ_LABELS__", labels_json)
}

/// `studioFillJs`: isi kolom Studio dari peran (title/description/
/// date/time) — cari dari aria-label/placeholder (EN+ID), isi focus +
/// select-all + insertText, fallback setter + event. Balik
/// `"len|120 karakter pertama isi"`.
pub fn studio_fill_js(role: &str, text: &str) -> String {
    let t = r##"(function(role,text){var fields=[...document.querySelectorAll('textarea,[contenteditable],input,[role="textbox"]')].filter(function(t){return t.offsetParent!==null;});function sig(t){return ((t.getAttribute('aria-label')||'')+' '+(t.getAttribute('placeholder')||'')+' '+(t.getAttribute('name')||'')).toLowerCase();}var pick=null;for(var i=0;i<fields.length;i++){var s=sig(fields[i]);if(role==='title'&&(s.indexOf('title')>=0||s.indexOf('judul')>=0)){pick=fields[i];break;}if(role==='description'&&(s.indexOf('description')>=0||s.indexOf('deskripsi')>=0||s.indexOf('tell viewers')>=0||s.indexOf('ceritakan tentang video')>=0)){pick=fields[i];break;}if(role==='date'&&(s.indexOf('date')>=0||s.indexOf('tanggal')>=0)){pick=fields[i];break;}if(role==='time'&&(s.indexOf('time')>=0||s.indexOf('waktu')>=0)){pick=fields[i];break;}}if(!pick)return '0|';pick.focus();try{pick.setSelectionRange(0,pick.value.length);}catch(e){}try{document.execCommand('selectAll',false,null);}catch(e2){}var ok=false;try{ok=document.execCommand('insertText',false,text);}catch(e3){}var cur=pick.value||pick.textContent||'';if(!ok||cur.length===0||cur.indexOf(text.slice(0,20))<0){if(pick.tagName==='TEXTAREA'){var st=Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype,'value').set;st.call(pick,text);}else if(pick.tagName==='INPUT'){var st2=Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype,'value').set;st2.call(pick,text);}else{pick.textContent=text;}try{pick.dispatchEvent(new InputEvent('input',{bubbles:true,cancelable:true,inputType:'insertText',data:text}));}catch(e4){}pick.dispatchEvent(new Event('input',{bubbles:true}));try{pick.dispatchEvent(new Event('change',{bubbles:true}));}catch(e5){}}var v=pick.value||pick.textContent||'';return String(v.length)+'|'+v.slice(0,120);})('__SENZ_ROLE__',__SENZ_TEXT__)"##;
    let t = sub(t, "__SENZ_ROLE__", role);
    sub(&t, "__SENZ_TEXT__", &json_quote(text))
}

/// `studioDumpJs`: dump kontrol terlihat (maks 15 tombol + 8 kolom).
pub fn studio_dump_js() -> String {
    r##"(function(){var bs=[...document.querySelectorAll('button')].filter(function(b){return b.offsetParent!==null;}).slice(0,15);var bl=bs.map(function(b){return (b.getAttribute('aria-label')||(b.textContent||'').trim()).replace(/[|,]/g,' ').slice(0,40);});var fs=[...document.querySelectorAll('textarea,[contenteditable],input,[role="textbox"]')].filter(function(t){return t.offsetParent!==null;}).slice(0,8);var fl=fs.map(function(t){return (t.tagName+'|'+(t.getAttribute('aria-label')||t.getAttribute('placeholder')||'')).replace(/[|,]/g,' ').slice(0,50);});return 'tombol: '+bl.join(',')+' || kolom: '+fl.join(',');})()"##.to_string()
}

/// `studioDashboardJs` (v0.1.61): urai ringkasan channel dari innerText.
/// Balik `'§'`-delimited: `channel§subs§views28§watch28§top5`
/// (top5 = `judul^views`, dipisah `~`).
pub fn studio_dashboard_js() -> String {
    r##"(function(){try{var txt=document.body?document.body.innerText:'';function clean(s){return (s||'').replace(/["\\§|^~]/g,' ').replace(/\s+/g,' ').trim();}var channel='',subs='',views='',watch='',top='';var m=txt.match(/Your channel\s*\n([^\n]+)/)||txt.match(/Channel Anda\s*\n([^\n]+)/);if(!m){var m2=txt.match(/Your channel\s+([^\\n]+?)(?:\s+Dashboard|\s+Dasbor|\s+Content|\s+Konten|$)/)||txt.match(/Channel Anda\s+([^\\n]+?)(?:\s+Dashboard|\s+Dasbor|\s+Content|\s+Konten|$)/);if(m2)channel=clean(m2[1]);}else channel=clean(m[1]);m=txt.match(/Current subscribers\s*\n?\s*([\d.,]+)/)||txt.match(/Subscriber saat ini\s*\n?\s*([\d.,]+)/);if(m)subs=m[1];m=txt.match(/Views\s+([\d.,]+[KM]?)\s*[—–-]\s*Watch time \(hours\)\s+([\d.,]+)/)||txt.match(/Penayangan\s+([\d.,]+[KM]?)\s*[—–-]\s*Waktu tonton \(jam\)\s+([\d.,]+)/);if(m){views=m[1];watch=m[2];}var i1=txt.indexOf('Top content');if(i1<0)i1=txt.indexOf('Konten teratas');var ends=['View realtime data','Lihat data realtime','Recent subscribers','Subscriber terbaru','Create your first post','Buat postingan pertama'];var i2=-1;for(var e=0;e<ends.length;e++){var j=txt.indexOf(ends[e],i1);if(j>=0&&(i2<0||j<i2))i2=j;}var sec=i1>=0?txt.substring(i1,i2>=0?i2:txt.length):'';var lines=sec.split('\n').map(function(s){return clean(s);}).filter(function(s){return s.length>0;});var items=[];var cur='';for(var i=0;i<lines.length;i++){var L=lines[i];if(/^(Top content|Konten teratas|Last 48 hours|48 jam terakhir|Views|Penayangan)$/.test(L))continue;var mm=L.match(/^(.*?)\s+([\d.,]+\s*[KM]?)$/);if(mm&&mm[1].length>0&&!/^(Views|Penayangan|Ranking|First|Go to|Lihat)/.test(mm[1])){items.push(clean(mm[1])+'^'+mm[2].trim());cur='';if(items.length>=5)break;}else if(/^[\d.,]+\s*[KM]?$/.test(L)){if(cur){items.push(cur+'^'+L);cur='';if(items.length>=5)break;}}else{cur=cur?cur+' '+L:L;}}top=items.join('~');return [channel,subs,views,watch,top].join('§');}catch(e){return '§§§§';}})()"##.to_string()
}

/// `studioDashboardReadyJs` (v0.1.61): dasbor siap diurai bila teks
/// khasnya sudah ada + ada angka (`"1"` / `"0"`).
pub fn studio_dashboard_ready_js() -> String {
    r##"(function(){var t=document.body?document.body.innerText:'';var hasSubs=t.indexOf('Current subscribers')>=0||t.indexOf('Subscriber saat ini')>=0;var hasDash=t.indexOf('Channel dashboard')>=0||t.indexOf('Dasbor channel')>=0;var hasNum=/\d/.test(t);return ((hasSubs||hasDash)&&hasNum)?'1':'0';})()"##.to_string()
}

/// `studioInterstitialJs` (v0.1.62): interstitial "Try out the YouTube
/// Studio app" — balik `'clean'` / `'clicked'` / `'notfound'`.
/// "GET THE APP" tidak pernah diklik (membuka Play Store).
pub fn studio_interstitial_js() -> String {
    r##"(function(){var t=(document.body?document.body.innerText:'')||'';var low=t.toLowerCase();var inter=low.indexOf('try out the youtube studio app')>=0||low.indexOf('continue to studio')>=0||low.indexOf('lanjutkan ke studio')>=0||low.indexOf('coba aplikasi youtube studio')>=0;if(!inter)return 'clean';var labels=['continue to studio','lanjutkan ke studio'];var els=[...document.querySelectorAll('button,a,div,span,[role="button"],[role="link"],[onclick]')].filter(function(e){return e.offsetParent!==null;});for(var k=0;k<labels.length;k++){var best=null,bestDepth=-1;for(var i=0;i<els.length;i++){var tx=(els[i].textContent||'').trim().toLowerCase();if(tx===labels[k]){var d=0,p=els[i].parentElement;while(p){d++;p=p.parentElement;}if(d>bestDepth){bestDepth=d;best=els[i];}}}if(best){best.click();return 'clicked';}}return 'notfound';})()"##.to_string()
}

/// `studioDashboardAppearedJs` (v0.1.62): dasbor muncul — tombol Create
/// ada ATAU teks khas dasbor ada (`"1"` / `"0"`).
pub fn studio_dashboard_appeared_js() -> String {
    r##"(function(){var t=(document.body?document.body.innerText:'')||'';if(t.indexOf('Channel dashboard')>=0||t.indexOf('Dasbor channel')>=0)return '1';var bs=[...document.querySelectorAll('button')].filter(function(b){return b.offsetParent!==null;});for(var i=0;i<bs.length;i++){var l=(bs[i].getAttribute('aria-label')||'').trim().toLowerCase();var tx=(bs[i].textContent||'').trim().toLowerCase();if(l==='create'||l==='buat'||tx==='create'||tx==='buat')return '1';}return '0';})()"##.to_string()
}

/// `studioCreateProbeJs` (v0.1.66): probe tombol Create —
/// `"ditemukan|terlihat|tag|x,y,w,h|dalamViewport|menu"`.
pub fn studio_create_probe_js(labels_json: &str) -> String {
    let t = r##"(function(labels){function vis(b){if(b.offsetParent===null)return false;var r=b.getBoundingClientRect();if(r.width<=0||r.height<=0||r.bottom<=0||r.right<=0||r.top>=window.innerHeight||r.left>=window.innerWidth)return false;var cs=getComputedStyle(b);return cs.visibility!=='hidden'&&cs.display!=='none'&&parseFloat(cs.opacity)>0;}var bs=[...document.querySelectorAll('button,a,[role="button"],[role="menuitem"],[role="option"],[role="link"],li')].filter(function(b){return !b.disabled;});var found=0,seen=0,pick=null;for(var k=0;k<labels.length;k++){for(var i=0;i<bs.length;i++){var l=(bs[i].getAttribute('aria-label')||'').trim().toLowerCase();var tx=(bs[i].textContent||'').trim().toLowerCase();if(l===labels[k]||tx===labels[k]){found++;if(vis(bs[i])){seen++;if(!pick)pick=bs[i];}}}}var tag='none',rect='none',inVp='0';if(pick){tag=pick.tagName;var r=pick.getBoundingClientRect();rect=Math.round(r.left)+','+Math.round(r.top)+','+Math.round(r.width)+','+Math.round(r.height);inVp=(r.bottom>0&&r.right>0&&r.top<window.innerHeight&&r.left<window.innerWidth)?'1':'0';}var t=document.body?document.body.innerText:'';var menu=(t.indexOf('Upload videos')>=0||t.indexOf('Upload video')>=0||t.indexOf('Unggah video')>=0)?'1':'0';return found+'|'+seen+'|'+tag+'|'+rect+'|'+inVp+'|'+menu;})(__SENZ_LABELS__)"##;
    sub(t, "__SENZ_LABELS__", labels_json)
}

/// `studioVideosJs`: daftar Content — baris `judul^url-edit^visibilitas^
/// tanggal^views` (dipisah `~`, maks 10, unik per id).
pub fn studio_videos_js() -> String {
    r##"(function(){try{var rows=[];var seen={};var links=[...document.querySelectorAll('a[href*="/video/"]')].filter(function(a){return a.offsetParent!==null;});for(var i=0;i<links.length&&rows.length<10;i++){var h=links[i].getAttribute('href')||'';if(h.indexOf('/edit')<0)continue;var mm=h.match(/\/video\/([A-Za-z0-9_-]{11})/);if(!mm)continue;if(seen[mm[1]])continue;seen[mm[1]]=1;var t=(links[i].textContent||'').replace(/["\\§|^~]/g,' ').replace(/\s+/g,' ').trim();if(!t||t.length<2)continue;var row=links[i];for(var d=0;d<5&&row.parentElement;d++){row=row.parentElement;if((row.innerText||'').length>80)break;}var rt=(row.innerText||'').replace(/\s+/g,' ');var vis='';if(/Scheduled|Dijadwalkan/i.test(rt))vis='scheduled';else if(/Public|Publik/i.test(rt))vis='public';else if(/Private|Pribadi/i.test(rt))vis='private';else if(/Unlisted|Tidak publik/i.test(rt))vis='unlisted';var dm=rt.match(/(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)\s+\d{1,2},\s+\d{4}/)||rt.match(/(\d{1,2})\s+(Jan|Feb|Mar|Apr|Mei|Jun|Jul|Agu|Sep|Okt|Nov|Des)\s+(\d{4})/);var date=dm?dm[0]:'';var after=dm?rt.substring(rt.indexOf(dm[0])+dm[0].length):rt;var vm=after.match(/([\d.,]+[KM]?)/);var views=vm?vm[1].trim():'';rows.push(t+'^'+location.origin+'/video/'+mm[1]+'/edit'+'^'+vis+'^'+date+'^'+views);}return rows.join('~');}catch(e){return '';}})()"##.to_string()
}

/// `runStudioUploadDiagnose` langkah 1: `"create|signedin|lang"` —
/// tombol Create ada? sudah login? bahasa UI (format tanggal).
pub fn studio_upload_diagnose_js() -> String {
    r##"(function(){var bs=[...document.querySelectorAll('button')].filter(function(b){return b.offsetParent!==null;});var create=0;for(var i=0;i<bs.length;i++){var l=(bs[i].getAttribute('aria-label')||'').trim().toLowerCase();var tx=(bs[i].textContent||'').trim().toLowerCase();if(l==='create'||l==='buat'||tx==='create'||tx==='buat'){create=1;break;}}var t=document.body?document.body.innerText||'':'';var signedin=t.indexOf('Sign in to continue to YouTube')<0&&t.indexOf('Login untuk melanjutkan ke YouTube')<0;var id=(t.indexOf('Dasbor channel')>=0||t.indexOf('Konten channel')>=0||t.indexOf('Jadwalkan')>=0)?'id':'en';return create+'|'+(signedin?'1':'0')+'|'+id;})()"##.to_string()
}

/// `runStudioUploadDiagnose` verifyJs: menu Create kebuka (teks
/// "Upload videos" ada) — `"1"` / `"0"`.
pub fn studio_create_menu_open_js() -> String {
    r##"(function(){var t=document.body?document.body.innerText||'':'';return (t.indexOf('Upload videos')>=0||t.indexOf('Upload video')>=0||t.indexOf('Unggah video')>=0)?'1':'0';})()"##.to_string()
}

/// `runStudioClickUploadMenu` verifyJs: menu ketutup (item "Upload
/// videos" hilang) — `"1"` / `"0"`.
pub fn studio_upload_menu_gone_js() -> String {
    r##"(function(){var els=[...document.querySelectorAll('button,a,[role="menuitem"]')].filter(function(e){return e.offsetParent!==null;});for(var i=0;i<els.length;i++){var t=(els[i].textContent||'').trim().toLowerCase();if(t==='upload videos'||t==='upload video'||t==='unggah video')return '0';}return '1';})()"##.to_string()
}

/// `runStudioGoContent` hrefJs: klik link `a[href*="/videos"]` pertama.
pub fn studio_go_content_href_js() -> String {
    r##"(function(){var as=[...document.querySelectorAll('a[href*="/videos"]')].filter(function(a){return a.offsetParent!==null;});if(as.length>0){as[0].click();return '1';}return '0';})()"##.to_string()
}

/// `runStudioGoContent` verifyJs: pathname mengandung `/videos`.
pub fn studio_go_content_verify_js() -> String {
    r##"(function(){return (location.pathname.indexOf('/videos')>=0)?'1':'0';})()"##.to_string()
}

/// `studioSelectFilesJs` (v0.1.63, diubah v0.1.64): posisi tengah
/// "Select files" di dialog upload (`"x|y"` CSS px) atau `"0"`.
/// Elemen paling dalam menang; di-scroll ke tengah viewport dulu.
pub fn studio_select_files_js(labels_json: &str) -> String {
    let t = r##"(function(labels){var root=document.querySelector('ytcp-uploads-dialog')||document;var els=[...root.querySelectorAll('button,a,div,span,[role="button"],[role="link"],[onclick]')].filter(function(e){return e.offsetParent!==null;});for(var k=0;k<labels.length;k++){var best=null,bestDepth=-1;for(var i=0;i<els.length;i++){var tx=(els[i].textContent||'').trim().toLowerCase();if(tx===labels[k]){var d=0,p=els[i].parentElement;while(p){d++;p=p.parentElement;}if(d>bestDepth){bestDepth=d;best=els[i];}}}if(best){try{best.scrollIntoView({block:'center'});}catch(e){}var r=best.getBoundingClientRect();if(r.width>0&&r.height>0){return (r.left+r.width/2)+'|'+(r.top+r.height/2);}return '0';}}return '0';})(__SENZ_LABELS__)"##;
    sub(t, "__SENZ_LABELS__", labels_json)
}

/// `runStudioWaitDialog` (v0.1.61–0.1.64): `"dialogOpen|fileSeen|
/// hasInput|hasDlg"` — dialog kebuka + nama file terlihat.
/// `file_name` = nama file upload (boleh kosong -> `""`).
pub fn studio_wait_dialog_js(file_name: &str) -> String {
    let t = r##"(function(){var dlg=document.querySelector('ytcp-uploads-dialog');var scope=dlg||document;var hasTitle=0;var tas=[...scope.querySelectorAll('textarea,[contenteditable],input,[role="textbox"]')].filter(function(t){return t.offsetParent!==null;});for(var i=0;i<tas.length;i++){var s=((tas[i].getAttribute('aria-label')||'')+' '+(tas[i].getAttribute('placeholder')||'')).toLowerCase();if(s.indexOf('title')>=0||s.indexOf('judul')>=0){hasTitle=1;break;}}var heading=0;if(dlg){var ht=(dlg.innerText||'').toLowerCase();if(ht.indexOf('upload videos')>=0||ht.indexOf('upload video')>=0||ht.indexOf('unggah video')>=0)heading=1;}var fname=__SENZ_FILE__;var fileSeen=0;if(fname){var t=document.body?document.body.innerText:'';var base=fname.replace(/\.[^.]+$/,'');if(t.indexOf(fname)>=0||t.indexOf(base)>=0)fileSeen=1;else{var ins=[...document.querySelectorAll('input,textarea')];for(var q=0;q<ins.length;q++){var v=ins[q].value||'';if(v&&v.indexOf(base)>=0){fileSeen=1;break;}}}}var hasInput=!!document.querySelector('input[type="file"]');return (hasTitle||heading?'1':'0')+'|'+fileSeen+'|'+(hasInput?'1':'0')+'|'+(dlg?'1':'0');})()"##;
    sub(t, "__SENZ_FILE__", &json_quote(file_name))
}

/// `runStudioWaitDialog` diagJs (dialog tidak kebuka): 300 karakter
/// pertama teks halaman + ada/tidaknya dialog dan file-input.
pub fn studio_wait_dialog_diag_js() -> String {
    r##"(function(){var t=(document.body?document.body.innerText:'')||'';var head=t.replace(/\s+/g,' ').trim().slice(0,300);var hasDlg=!!document.querySelector('ytcp-uploads-dialog');var hasInput=!!document.querySelector('input[type="file"]');return head+' | dialog:'+(hasDlg?'ya':'tidak')+' | file-input:'+(hasInput?'ya':'tidak');})()"##.to_string()
}

/// `waitStudioProcessing` langkah 7: `"done|pct"` — pemrosesan selesai
/// (maks 30 menit: 180x10 dtk). Dibaca dari dialog upload saja.
pub fn studio_processing_js() -> String {
    r##"(function(){var dlg=document.querySelector('ytcp-uploads-dialog')||document.body;var t=dlg.innerText||'';var done=/processing complete|pemrosesan selesai/i.test(t)||(/upload complete|upload selesai/i.test(t)&&!/processing|memproses/i.test(t));var pct=(t.match(/(\d+)%/)||[])[1]||'';return (done?'1':'0')+'|'+pct;})()"##.to_string()
}

/// `runStudioNext` verifyJs langkah 8: isi KHAS langkah tujuan —
/// elements = "Add an end screen" / "Add cards"; checks = copyright /
/// "No issues found"; visibility = radio/button "Schedule".
pub fn studio_next_verify_js(step: &str) -> String {
    match step {
        "elements" => r##"(function(){var d=document.querySelector('ytcp-uploads-dialog')||document;var t=d.innerText||'';return (t.indexOf('Add an end screen')>=0||t.indexOf('Tambah layar akhir')>=0||t.indexOf('Add cards')>=0||t.indexOf('Tambah kartu')>=0)?'1':'0';})()"##.to_string(),
        "checks" => r##"(function(){var d=document.querySelector('ytcp-uploads-dialog')||document;var t=d.innerText||'';return (/copyright|hak cipta/i.test(t)||t.indexOf('No issues found')>=0||t.indexOf('Tidak ada masalah')>=0)?'1':'0';})()"##.to_string(),
        _ => r##"(function(){var d=document.querySelector('ytcp-uploads-dialog')||document;var t=d.innerText||'';return (t.indexOf('Schedule')>=0||t.indexOf('Jadwalkan')>=0)?'1':'0';})()"##.to_string(),
    }
}

/// `waitStudioNextEnabled`: tombol Next ketemu? `"1"` / `"disabled"` / `"0"`.
pub fn studio_next_enabled_js() -> String {
    r##"(function(){var root=document.querySelector('ytcp-uploads-dialog')||document;var bs=[...root.querySelectorAll('button')].filter(function(b){return b.offsetParent!==null;});for(var i=0;i<bs.length;i++){var l=(bs[i].getAttribute('aria-label')||'').trim().toLowerCase();var tx=(bs[i].textContent||'').trim().toLowerCase();if(l==='next'||l==='berikutnya'||tx==='next'||tx==='berikutnya'){return bs[i].disabled?'disabled':'1';}}return '0';})()"##.to_string()
}

/// `runStudioClickPublish` verifyJs: dialog upload ketutup (kolom judul
/// hilang) — `"1"` / `"0"`.
pub fn studio_click_publish_verify_js() -> String {
    r##"(function(){var tas=[...document.querySelectorAll('textarea,[contenteditable],input,[role="textbox"]')].filter(function(t){return t.offsetParent!==null;});for(var i=0;i<tas.length;i++){var s=((tas[i].getAttribute('aria-label')||'')+' '+(tas[i].getAttribute('placeholder')||'')).toLowerCase();if(s.indexOf('title')>=0||s.indexOf('judul')>=0)return '0';}return '1';})()"##.to_string()
}

/// `runStudioVerifyUploadCheck`: baris Content `judul^videoId`
/// (dipisah `~`) — video HARUS muncul di daftar (klik saja bukan bukti).
pub fn studio_verify_upload_check_js() -> String {
    r##"(function(){var rows=[];var links=[...document.querySelectorAll('a[href*="/video/"]')].filter(function(a){return a.offsetParent!==null;});for(var i=0;i<links.length;i++){var h=links[i].getAttribute('href')||'';if(h.indexOf('/edit')<0)continue;var mm=h.match(/\/video\/([A-Za-z0-9_-]{11})/);if(!mm)continue;var t=(links[i].textContent||'').replace(/\s+/g,' ').trim();if(t)rows.push(t+'^'+mm[1]);}return rows.join('~');})()"##.to_string()
}

/// `failStudioWithEvidence` diagJs: 300 karakter pertama teks halaman.
pub fn studio_evidence_diag_js() -> String {
    r##"(function(){var t=(document.body?document.body.innerText:'')||'';return t.replace(/\s+/g,' ').trim().slice(0,300);})()"##.to_string()
}

// ================= Jembatan blob (v0.1.17–0.1.86 §6) =================

/// Skrip penangkap blob — CORE (v0.1.17, v0.1.81–0.1.82, v0.1.85
/// CODE-02, v0.1.86 §6): cache base64 per `URL.createObjectURL`,
/// relay antar frame via postMessage (`senz-get-blob` /
/// `senz-blob-data`), fetch di konteks pemilik blob, tag balasan relay
/// (req + nonce jembatan frame utama).
pub fn blob_core_js() -> String {
    r##"(function(){try{if(window.__senzBlobCache)return;window.__senzBlobCache={};window.__senzBlobNames={};window.__senzBlobDone=false;window.__senzPendingReqs={};window.__senzFetchTried={};window.__senzBlobReqFor={};window.__senzDiag=function(m){try{if(window.parent===window){if(window.SenzBlob)window.SenzBlob.onBlobDiag(m,window.__senzBridgeNonce);}else{window.parent.postMessage({type:'senz-diag',msg:m},'*');}}catch(e){}};try{window.__senzDiag('core: installed '+location.href);}catch(e){}window.__senzReplyBlob=function(u){var d=window.__senzBlobGet(u)||'';if(!d)return;var nm=window.__senzBlobName(u)||'';if(!nm){try{var as=document.querySelectorAll('a[download]');for(var ai=0;ai<as.length;ai++){if(as[ai].href===u&&as[ai].getAttribute('download')){nm=as[ai].getAttribute('download');break;}}}catch(e){}}try{window.__senzDiag('core: balas '+u.slice(-8));}catch(e){}var rq=(window.__senzBlobReqFor&&window.__senzBlobReqFor[u])||'';var tag='';try{tag=(window.top&&window.top.__senzBridgeNonce)||'';}catch(e){tag='';}var rp={type:'senz-blob-data',url:u,data:d,name:nm,req:rq,tag:tag};if(window.parent&&window.parent!==window){window.parent.postMessage(rp,'*');}else{try{window.__senzBlobDone=true;}catch(e){}if(window.SenzBlob)window.SenzBlob.onBlobData(d,nm,window.__senzBridgeNonce);}};window.__senzFlushPending=function(u){if(!window.__senzPendingReqs[u])return;delete window.__senzPendingReqs[u];window.__senzReplyBlob(u);};window.__senzBlobGet=function(u){return window.__senzBlobCache[u]||'';};window.__senzBlobName=function(u){return window.__senzBlobNames[u]||'';};var _create=URL.createObjectURL.bind(URL);URL.createObjectURL=function(b){var u=_create(b);try{if(b&&b.size&&b.size<30*1024*1024){var keys=Object.keys(window.__senzBlobCache);if(keys.length>=5){delete window.__senzBlobCache[keys[0]];}var r=new FileReader();r.onloadend=function(){var s=r.result||'';var i=s.indexOf(',');window.__senzBlobCache[u]=i>=0?s.substring(i+1):s;try{window.__senzFlushPending&&window.__senzFlushPending(u);}catch(e){}};r.readAsDataURL(b);}}catch(e){}return u;};var _revoke=URL.revokeObjectURL.bind(URL);URL.revokeObjectURL=function(u){setTimeout(function(){try{_revoke(u);}catch(e){}try{delete window.__senzBlobCache[u];}catch(e){}},60000);};var _click=HTMLAnchorElement.prototype.click;HTMLAnchorElement.prototype.click=function(){try{var h=this.href||'';var d=this.getAttribute('download');if(h.indexOf('blob:')===0&&d){window.__senzBlobNames[h]=d;}}catch(e){}return _click.call(this);};try{var _dd=Object.getOwnPropertyDescriptor(HTMLAnchorElement.prototype,'download');if(_dd&&_dd.set){var _ds=_dd.set;Object.defineProperty(HTMLAnchorElement.prototype,'download',{configurable:true,enumerable:_dd.enumerable,get:_dd.get,set:function(v){try{var h=this.href||'';if(h.indexOf('blob:')===0&&v){window.__senzBlobNames[h]=String(v);}}catch(e){}return _ds.call(this,v);}});}}catch(e){}window.addEventListener('message',function(ev){try{var m=ev.data||{};if(m&&m.type==='senz-get-blob'&&m.url){try{window.__senzDiag('core: req '+m.url.slice(-8)+' cache='+(window.__senzBlobGet(m.url)?'ada':'kosong'));}catch(e){}window.__senzBlobReqFor[m.url]=m.req||'';if(window.__senzBlobGet(m.url)){window.__senzReplyBlob(m.url);}else{window.__senzPendingReqs[m.url]=true;setTimeout(function(){try{delete window.__senzPendingReqs[m.url];}catch(e){}},20000);try{if(!window.__senzFetchTried[m.url]){window.__senzFetchTried[m.url]=true;try{window.__senzDiag('core: fetch-try '+m.url.slice(-8));}catch(e){}fetch(m.url).then(function(r){if(!r.ok){try{window.__senzDiag('core: fetch-gagal http '+r.status);}catch(e){}return null;}return r.blob();}).then(function(b){if(!b)return;var rr=new FileReader();rr.onloadend=function(){var s=rr.result||'';var i=s.indexOf(',');var d=i>=0?s.substring(i+1):s;try{window.__senzBlobCache[m.url]=d;}catch(e){}try{window.__senzDiag('core: fetch-ok '+m.url.slice(-8));}catch(e){}window.__senzReplyBlob(m.url);};rr.onerror=function(){try{window.__senzDiag('core: fetch-gagal reader');}catch(e){}};rr.readAsDataURL(b);}).catch(function(e){try{window.__senzDiag('core: fetch-gagal '+(e&&e.message?e.message:e));}catch(e){}});}}catch(e){try{window.__senzDiag('core: fetch-gagal js '+e.message);}catch(e){}}}try{var fs=document.querySelectorAll('iframe');for(var i=0;i<fs.length;i++){try{fs[i].contentWindow.postMessage(m,'*');}catch(e){}}}catch(e){}}else if(m&&m.type==='senz-blob-data'){if(window.parent===window){if(m.url===window.__senzPendingBlobUrl&&m.data&&!window.__senzBlobDone){var okReq=!window.__senzBlobReqId||m.req===window.__senzBlobReqId;var okTag=!!(m.tag&&window.__senzBridgeNonce&&m.tag===window.__senzBridgeNonce);if(!okReq||!okTag){try{window.__senzDiag('relay-reject: origin='+(ev.origin||'?')+' req='+(okReq?'ok':'salah')+' tag='+(okTag?'ok':'salah'));}catch(e){}}else{var nm=m.name||'';try{nm=nm||window.__senzBlobName(m.url)||'';}catch(e){}window.__senzBlobDone=true;window.SenzBlob.onBlobData(m.data,nm,window.__senzBridgeNonce);}}}else if(m.data){try{window.parent.postMessage(m,'*');}catch(e){}}}else if(m&&m.type==='senz-diag'){if(window.parent===window){try{if(window.SenzBlob)window.SenzBlob.onBlobDiag(m.msg,window.__senzBridgeNonce);}catch(e){}}else{try{window.parent.postMessage(m,'*');}catch(e){}}}}catch(e){}});}catch(e){}})();"##.to_string()
}

/// Perangkap iframe (v0.1.18, diperluas v0.1.81): menangkap iframe
/// srcdoc / data:text/html saat dimasukkan ke DOM atau saat srcdoc/src
/// di-set, lalu menyisipkan CORE yang sama ke dalamnya. `CORE` disisip
/// sebagai JSON-quoted string (seperti `JSONObject.quote(core)` Kotlin).
pub fn blob_trap_js(core: &str) -> String {
    let prefix = r##"(function(){try{if(window.__senzTrapInstalled)return;window.__senzTrapInstalled=true;var CORE="##;
    let suffix = r##";var wrap=function(h){try{if(!h||h.indexOf('__senzBlobCache')!==-1)return h;return h+'<scr'+'ipt>'+CORE+'</scr'+'ipt>';}catch(e){return h;}};var diag=function(m){try{if(window.parent===window){if(window.SenzBlob)window.SenzBlob.onBlobDiag(m,window.__senzBridgeNonce);}else{window.parent.postMessage({type:'senz-diag',msg:m},'*');}}catch(e){}};try{diag('trap: installed '+location.href+' frames='+(document.querySelectorAll?document.querySelectorAll('iframe').length:0));}catch(e){}var rewriteDataSrc=function(s){try{if(!s||s.indexOf('data:text/html')!==0)return s;var comma=s.indexOf(',');if(comma<0)return s;var head=s.substring(0,comma+1);var raw=s.substring(comma+1);var b64=head.indexOf(';base64')!==-1;var body=b64?atob(raw):decodeURIComponent(raw);var w=wrap(body);if(w===body)return s;diag('TRAP data: len='+body.length);return head+(b64?btoa(w):encodeURIComponent(w));}catch(e){return s;}};var trapOne=function(f){try{if(!f||f.__senzTrapped)return;f.__senzTrapped=true;var sd=null;try{sd=f.getAttribute('srcdoc');}catch(e){}if(sd){var w=wrap(sd);if(w!==sd){f.setAttribute('srcdoc',w);diag('TRAP srcdoc sandbox='+(f.getAttribute('sandbox')||'')+' len='+sd.length);}return;}var s='';try{s=f.getAttribute('src')||'';}catch(e){}var rs=rewriteDataSrc(s);if(rs!==s){f.setAttribute('src',rs);}}catch(e){}};var walkRoots=function(root,fn){try{fn(root);}catch(e){}try{var all=root.querySelectorAll('*');for(var j=0;j<all.length;j++){var sr=null;try{sr=all[j].shadowRoot;}catch(e){}if(sr)walkRoots(sr,fn);}}catch(e){}};var trapNode=function(n){try{if(!n)return;var trapIn=function(root){try{if(root.tagName==='IFRAME')trapOne(root);if(root.querySelectorAll){var fs=root.querySelectorAll('iframe');for(var i=0;i<fs.length;i++)trapOne(fs[i]);}}catch(e){}};walkRoots(n,trapIn);}catch(e){}};var _append=Node.prototype.appendChild;Node.prototype.appendChild=function(n){try{trapNode(n);}catch(e){}return _append.call(this,n);};var _insert=Node.prototype.insertBefore;Node.prototype.insertBefore=function(n,r){try{trapNode(n);}catch(e){}return _insert.call(this,n,r);};var _replace=Node.prototype.replaceChild;Node.prototype.replaceChild=function(n,o){try{trapNode(n);}catch(e){}return _replace.call(this,n,o);};var _setAttr=Element.prototype.setAttribute;Element.prototype.setAttribute=function(k,v){try{var kk=String(k).toLowerCase();if(this.tagName==='IFRAME'&&kk==='srcdoc'){v=wrap(String(v));}else if(this.tagName==='IFRAME'&&kk==='src'){v=rewriteDataSrc(String(v));}}catch(e){}return _setAttr.call(this,k,v);};try{var _d=Object.getOwnPropertyDescriptor(HTMLIFrameElement.prototype,'srcdoc');if(_d&&_d.set){var _s=_d.set;Object.defineProperty(HTMLIFrameElement.prototype,'srcdoc',{configurable:true,enumerable:_d.enumerable,get:_d.get,set:function(v){try{v=wrap(String(v));}catch(e){}return _s.call(this,v);}});}}catch(e){}try{var _d2=Object.getOwnPropertyDescriptor(HTMLIFrameElement.prototype,'src');if(_d2&&_d2.set){var _s2=_d2.set;Object.defineProperty(HTMLIFrameElement.prototype,'src',{configurable:true,enumerable:_d2.enumerable,get:_d2.get,set:function(v){try{v=rewriteDataSrc(String(v));}catch(e){}return _s2.call(this,v);}});}}catch(e){}var observeRoot=function(root){try{var _o=new MutationObserver(function(muts){for(var i=0;i<muts.length;i++){var m=muts[i];for(var j=0;j<m.addedNodes.length;j++)trapNode(m.addedNodes[j]);}});_o.observe(root,{childList:true,subtree:true});}catch(e){}};try{observeRoot(document.documentElement||document);}catch(e){}try{if(Element.prototype.attachShadow){var _as=Element.prototype.attachShadow;Element.prototype.attachShadow=function(init){var sr=_as.call(this,init);try{observeRoot(sr);}catch(e){}try{trapNode(sr);}catch(e){}return sr;};}}catch(e){}try{var _de=document.documentElement||document;walkRoots(_de,function(rt){try{if(rt!==_de)observeRoot(rt);}catch(e){}try{trapNode(rt);}catch(e){}});}catch(e){}try{var _iah=Element.prototype.insertAdjacentHTML;Element.prototype.insertAdjacentHTML=function(pos,html){var r=_iah.call(this,pos,html);try{trapNode(this);}catch(e){}return r;};}catch(e){}try{var _ihD=Object.getOwnPropertyDescriptor(Element.prototype,'innerHTML');if(_ihD&&_ihD.set){var _ihS=_ihD.set;Object.defineProperty(Element.prototype,'innerHTML',{configurable:true,enumerable:_ihD.enumerable,get:_ihD.get,set:function(v){var r=_ihS.call(this,v);try{trapNode(this);}catch(e){}return r;}});}}catch(e){}try{var _dw=Document.prototype.write;Document.prototype.write=function(){var r=_dw.apply(this,arguments);try{trapNode(document);}catch(e){}return r;};var _dwl=Document.prototype.writeln;Document.prototype.writeln=function(){var r=_dwl.apply(this,arguments);try{trapNode(document);}catch(e){}return r;};}catch(e){}window.__senzTrapRescan=function(){try{var n=0;var m=0;var k=0;var scan=function(root){try{var fs=root.querySelectorAll('iframe');for(var i=0;i<fs.length;i++){n++;var b=fs[i].__senzTrapped;try{trapOne(fs[i]);}catch(e){}if(fs[i].__senzTrapped&&!b)m++;}}catch(e){}try{var all=root.querySelectorAll('*');for(var j=0;j<all.length;j++){var sr=null;try{sr=all[j].shadowRoot;}catch(e){}if(sr){k++;scan(sr);}}}catch(e){}};try{trapNode(document.documentElement||document);}catch(e){}scan(document);return 'iframes='+n+' trapped='+m+' shadowRoots='+k;}catch(e){return 'iframes=? trapped=? shadowRoots=?';}};try{trapNode(document.documentElement||document);}catch(e){}}catch(e){}})();"##;
    format!("{}{}{}", prefix, json_quote(core), suffix)
}

/// `blobInjectScript()` (v0.1.17–0.1.82): CORE + TRAP — disisipkan ke
/// SETIAP dokumen (frame utama + iframe) lewat shouldInterceptRequest
/// dan evaluateJavascript di onPageFinished.
pub fn blob_inject_script() -> String {
    let core = blob_core_js();
    let trap = blob_trap_js(&core);
    format!("{}{}", core, trap)
}

/// Path semu skrip penangkap blob (v0.1.75, audit #3).
pub const TRAP_SCRIPT_PATH: &str = "/__senzspace_blob_trap_v1.js";

/// `downloadBlob` (v0.1.17, diperbaiki v0.1.81): ambil isi blob —
/// 1) cache frame utama, 2) tanya semua iframe via postMessage,
/// 3) fallback rekam-ulang via MediaRecorder, 4) XHR terakhir.
/// `dl_url` di-escape seperti Kotlin (`\` -> `\\`, `'` -> `\'`).
pub fn download_blob_js(dl_url: &str) -> String {
    let escaped = dl_url.replace('\\', "\\\\").replace('\'', "\\'");
    let t = r##"(function(){try{var url='__SENZ_URL__';window.__senzPendingBlobUrl=url;window.__senzBlobReqId='rq'+Date.now().toString(36)+Math.floor(Math.random()*1e6).toString(36);window.__senzBlobDone=false;window.__senzXhrTried=false;window.__senzFallbackErr='';var name='';try{name=(window.__senzBlobName&&window.__senzBlobName(url))||'';}catch(e){}if(!name){try{var as=document.querySelectorAll('a[download]');for(var ai=0;ai<as.length;ai++){if(as[ai].href===url&&as[ai].getAttribute('download')){name=as[ai].getAttribute('download');break;}}}catch(e){}}var cached='';try{cached=(window.__senzBlobGet&&window.__senzBlobGet(url))||'';}catch(e){}var senzAllIframes=function(){var out=[];var walk=function(root){try{var els=root.querySelectorAll('iframe');for(var i=0;i<els.length;i++)out.push(els[i]);var all=root.querySelectorAll('*');for(var j=0;j<all.length;j++){var sr=null;try{sr=all[j].shadowRoot;}catch(e){}if(sr)walk(sr);}}catch(e){}};walk(document);return out;};var fs0=senzAllIframes();try{window.SenzBlob.onBlobDiag('dl url='+url.slice(0,60)+',iframes='+fs0.length+',hit='+(cached!==''),window.__senzBridgeNonce);}catch(e){}try{if(window.__senzTrapRescan){var sc=window.__senzTrapRescan();try{window.SenzBlob.onBlobDiag('dl scan: '+sc,window.__senzBridgeNonce);}catch(e){}}}catch(e){}if(cached){window.__senzBlobDone=true;window.SenzBlob.onBlobData(cached,name,window.__senzBridgeNonce);return;}var postAll=function(){var fs=senzAllIframes();for(var i=0;i<fs.length;i++){try{fs[i].contentWindow.postMessage({type:'senz-get-blob',url:url,req:window.__senzBlobReqId},'*');}catch(e){}}};var postSelf=function(){try{window.postMessage({type:'senz-get-blob',url:url,req:window.__senzBlobReqId},'*');}catch(e){}};postAll();postSelf();setTimeout(function(){try{if(window.__senzBlobDone)return;postAll();postSelf();}catch(e){}},3000);var senzTryXhr=function(){try{if(window.__senzBlobDone)return;if(window.__senzXhrTried)return;window.__senzXhrTried=true;var xhr=new XMLHttpRequest();xhr.open('GET',url,true);xhr.responseType='blob';xhr.timeout=30000;xhr.onload=function(){var r=new FileReader();r.onloadend=function(){if(window.__senzBlobDone)return;window.__senzBlobDone=true;var s=r.result||'';var i=s.indexOf(',');window.SenzBlob.onBlobData(i>=0?s.substring(i+1):s,name,window.__senzBridgeNonce);};r.onerror=function(){window.SenzBlob.onBlobError('reader-error',window.__senzBridgeNonce);};r.readAsDataURL(xhr.response);};xhr.onerror=function(){var fb=window.__senzFallbackErr||'';window.SenzBlob.onBlobError('xhr-error status='+xhr.status+(fb?(' (fallback gagal: '+fb+')'):''),window.__senzBridgeNonce);};xhr.ontimeout=function(){window.SenzBlob.onBlobError('xhr-timeout',window.__senzBridgeNonce);};xhr.send();}catch(e){window.SenzBlob.onBlobError('js-exception '+e.message,window.__senzBridgeNonce);}};var senzTryRecorder=function(){try{var findAudio=function(root){try{var aus=root.querySelectorAll('audio');for(var ai2=0;ai2<aus.length;ai2++){if(aus[ai2].src===url)return {el:aus[ai2],sh:(root!==document)};}}catch(e){}try{var all=root.querySelectorAll('*');for(var j=0;j<all.length;j++){var sr=null;try{sr=all[j].shadowRoot;}catch(e){}if(sr){var r=findAudio(sr);if(r)return r;}}}catch(e){}return null;};var found=findAudio(document);var a=found?found.el:null;var audioInShadow=found?found.sh:false;var shadowFail=function(rs){try{if(audioInShadow&&window.SenzBlob)window.SenzBlob.onBlobDiag('fallback: audio ketemu di shadow DOM tapi '+rs,window.__senzBridgeNonce);}catch(e){}};if(!a){try{window.SenzBlob.onBlobDiag('fallback: tidak ada <audio> untuk url ini',window.__senzBridgeNonce);}catch(e){}senzTryXhr();return;}var dur=(a.duration&&isFinite(a.duration))?a.duration:60;try{window.SenzBlob.onBlobDiag('fallback: rekam ulang audio durasi='+Math.ceil(dur)+' dtk'+(audioInShadow?' di shadow DOM':''),window.__senzBridgeNonce);}catch(e){}try{window.SenzBlob.onBlobFallbackStart(String(Math.ceil(dur)),window.__senzBridgeNonce);}catch(e){}var stream=null;try{stream=a.captureStream?a.captureStream():(a.mozCaptureStream?a.mozCaptureStream():null);}catch(e){}if(!stream){shadowFail('captureStream tidak tersedia');window.__senzFallbackErr='captureStream tidak tersedia';senzTryXhr();return;}var mime='';try{if(window.MediaRecorder&&MediaRecorder.isTypeSupported('audio/webm;codecs=opus'))mime='audio/webm;codecs=opus';}catch(e){}var rec=null;var dead=false;try{rec=mime?new MediaRecorder(stream,{mimeType:mime}):new MediaRecorder(stream);}catch(e){shadowFail('MediaRecorder tidak bisa dibuat');window.__senzFallbackErr='MediaRecorder tidak bisa dibuat ('+(e.message||e)+')';senzTryXhr();return;}var chunks=[];var stopped=false;rec.ondataavailable=function(e){if(e.data&&e.data.size)chunks.push(e.data);};rec.onstop=function(){if(dead)return;try{var b=new Blob(chunks,{type:rec.mimeType||'audio/webm'});var r=new FileReader();r.onloadend=function(){if(dead)return;if(window.__senzBlobDone)return;window.__senzBlobDone=true;var s=r.result||'';var i=s.indexOf(',');window.SenzBlob.onBlobData(i>=0?s.substring(i+1):s,name,window.__senzBridgeNonce);};r.onerror=function(){window.SenzBlob.onBlobError('fallback: reader-error',window.__senzBridgeNonce);};r.readAsDataURL(b);}catch(e){window.SenzBlob.onBlobError('fallback: '+(e.message||e),window.__senzBridgeNonce);}};rec.onerror=function(){if(dead)return;window.__senzFallbackErr='recorder-error';senzTryXhr();};var maxMs=Math.min(300000,(dur+15)*1000);var stopOnce=function(){if(stopped)return;stopped=true;try{rec.stop();}catch(e){}try{a.pause();}catch(e){}};try{a.onended=function(){stopOnce();};}catch(e){}setTimeout(stopOnce,maxMs);try{a.currentTime=0;}catch(e){}var p=null;try{p=a.play();}catch(e){dead=true;shadowFail('play ditolak');window.__senzFallbackErr='play ditolak ('+(e.message||e)+')';senzTryXhr();return;}if(p&&p.catch){p.catch(function(e){if(dead)return;dead=true;try{rec.stop();}catch(e){}shadowFail('play ditolak');window.__senzFallbackErr='play ditolak ('+(e.message||e)+')';senzTryXhr();});}try{rec.start(1000);}catch(e){if(!dead){shadowFail('rec.start gagal');window.__senzFallbackErr='rec.start gagal ('+(e.message||e)+')';senzTryXhr();}}}catch(e){window.SenzBlob.onBlobError('fallback: js '+(e.message||e),window.__senzBridgeNonce);}};setTimeout(function(){try{if(window.__senzBlobDone)return;senzTryRecorder();}catch(e){window.SenzBlob.onBlobError('js-exception '+e.message,window.__senzBridgeNonce);}},15000);}catch(e){window.SenzBlob.onBlobError('js-exception '+e.message,window.__senzBridgeNonce);}})();"##;
    sub(t, "__SENZ_URL__", &escaped)
}

/// `downloadHttpViaWebView` (v0.1.24): unduh http(s) via WebView
/// + jembatan `SenzHttp` (fetch + onChunk base64). Template statis
/// (URL dikirim terpisah lewat `window.__senzDlUrl`).
pub fn download_http_js() -> String {
    r##"(function(){try{if(!window.SenzHttp){return;}window.SenzHttp.onDiag('fetch mulai',window.__senzBridgeNonce);fetch(window.__senzDlUrl,{credentials:'include'}).then(function(r){if(!r.ok){window.SenzHttp.onError('server menolak ('+r.status+')',window.__senzBridgeNonce);return null;}window.SenzHttp.onDiag('fetch ok total='+(r.headers.get('Content-Length')||'?'),window.__senzBridgeNonce);var cd=r.headers.get('Content-Disposition')||'';var nm='';var m=/filename\*?=([^;]+)/.exec(cd);if(m){nm=decodeURIComponent(m[1].replace(/^utf-8''/i,'').replace(/"/g,''));}window.SenzHttp.onMeta(r.headers.get('Content-Length')||'0',nm,window.__senzBridgeNonce);var reader=r.body.getReader();var pump=function(){return reader.read().then(function(res){if(res.done){window.SenzHttp.onDone(window.__senzBridgeNonce);return;}var v=res.value;var bin='';for(var j=0;j<v.length;j+=0x8000){bin+=String.fromCharCode.apply(null,v.subarray(j,j+0x8000));}window.SenzHttp.onChunk(btoa(bin),window.__senzBridgeNonce);return pump();});};return pump();}).catch(function(e){window.SenzHttp.onError(''+(e&&e.message?e.message:e),window.__senzBridgeNonce);});}catch(e){try{window.SenzHttp.onError('js '+e.message,window.__senzBridgeNonce);}catch(_){}}})();"##.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tulis semua template (dengan argumen contoh) ke
    /// `<temp>/executor-js/<nama>.js` supaya `node --check` bisa
    /// memvalidasi sintaks tiap blok (aturan BLOB 34). Dijalankan
    /// lewat `cargo test dump_templates_untuk_node_check`.
    #[test]
    fn dump_templates_untuk_node_check() {
        let dir = std::env::temp_dir().join("executor-js");
        let _ = std::fs::create_dir_all(&dir);
        let labels = crate::executor::json_string_array(&["create", "buat"]);
        let labels_next = crate::executor::json_string_array(&["next", "berikutnya"]);
        let names = crate::executor::json_string_array(&["naskah.md", "vo.txt"]);
        let cases: Vec<(&str, String)> = vec![
            ("page_snapshot", page_snapshot_js()),
            ("prompt_project", prompt_project_js("SSR CONTENT STUDIO")),
            (
                "prompt_pick_project",
                prompt_pick_project_js("SSR CONTENT STUDIO"),
            ),
            ("prompt_project_url", prompt_project_url_js()),
            ("prompt_diagnose", prompt_diagnose_js()),
            ("prompt_attach_menu_item", prompt_attach_menu_item_js()),
            ("prompt_attach_button", prompt_attach_button_js()),
            ("prompt_check_attached", prompt_check_attached_js(&names)),
            ("prompt_fill", prompt_fill_js("continue last checkpoint")),
            (
                "prompt_fill_verify",
                prompt_fill_verify_js("continue last checkpoint"),
            ),
            ("prompt_send", prompt_send_js("continue last checkpoint")),
            (
                "prompt_verify_send",
                prompt_verify_send_js("continue last checkpoint", 2, 5),
            ),
            ("tts_diagnose", tts_diagnose_js()),
            ("tts_model_flow", tts_model_flow_js()),
            (
                "tts_pick_model_card",
                tts_pick_model_card_js("Gemini 3.8 Flash Lite TTS"),
            ),
            (
                "tts_pick_model_entry",
                tts_pick_model_entry_js("Gemini 3.8 Flash Lite TTS"),
            ),
            ("tts_create_dialog", tts_create_dialog_js()),
            ("tts_dump_inventory", tts_dump_inventory_js()),
            ("tts_dump_menu", tts_dump_menu_js()),
            ("tts_click_style", tts_click_style_js("Very bright")),
            (
                "tts_style_button_label",
                tts_style_button_label_js("Very bright"),
            ),
            ("tts_dump_buttons", tts_dump_buttons_js()),
            ("tts_style_value", tts_style_value_js()),
            ("tts_style_field_find", tts_style_field_find_js()),
            (
                "tts_fill_voice",
                tts_fill_js("voice", "Very bright, high-pitched voice"),
            ),
            (
                "tts_fill_script",
                tts_fill_js("script", "Halo, ini naskah VO."),
            ),
            ("tts_click_style_field", tts_click_style_field_js()),
            ("tts_style_field_rect", tts_style_field_rect_js()),
            ("tts_style_field_state", tts_style_field_state_js()),
            ("tts_dump_style", tts_dump_style_js()),
            ("tts_close_speaker_sheet", tts_close_speaker_sheet_js()),
            ("tts_download_button_rect", tts_download_button_rect_js()),
            ("tts_speaker", tts_speaker_js()),
            ("tts_pick_speaker", tts_pick_speaker_js("Sadaltager")),
            ("tts_run", tts_run_js()),
            ("tts_done", tts_done_js()),
            (
                "direct_record",
                direct_record_js("Generated Audio November 24, 2026 - 6:31PM.webm"),
            ),
            (
                "studio_button_click",
                studio_button_js("click", &labels, false),
            ),
            (
                "studio_button_rect",
                studio_button_js("rect", &labels_next, true),
            ),
            ("studio_radio", studio_radio_js(&labels, true)),
            (
                "studio_fill_title",
                studio_fill_js("title", "Judul Video Tes"),
            ),
            (
                "studio_fill_description",
                studio_fill_js("description", "Deskripsi video."),
            ),
            ("studio_fill_date", studio_fill_js("date", "12/01/2026")),
            ("studio_fill_time", studio_fill_js("time", "09:00")),
            ("studio_dump", studio_dump_js()),
            ("studio_dashboard", studio_dashboard_js()),
            ("studio_dashboard_ready", studio_dashboard_ready_js()),
            ("studio_interstitial", studio_interstitial_js()),
            ("studio_dashboard_appeared", studio_dashboard_appeared_js()),
            ("studio_create_probe", studio_create_probe_js(&labels)),
            ("studio_videos", studio_videos_js()),
            ("studio_upload_diagnose", studio_upload_diagnose_js()),
            ("studio_create_menu_open", studio_create_menu_open_js()),
            ("studio_upload_menu_gone", studio_upload_menu_gone_js()),
            ("studio_go_content_href", studio_go_content_href_js()),
            ("studio_go_content_verify", studio_go_content_verify_js()),
            ("studio_select_files", studio_select_files_js(&labels)),
            (
                "studio_wait_dialog",
                studio_wait_dialog_js("video-final.mp4"),
            ),
            ("studio_wait_dialog_diag", studio_wait_dialog_diag_js()),
            ("studio_processing", studio_processing_js()),
            (
                "studio_next_verify_elements",
                studio_next_verify_js("elements"),
            ),
            ("studio_next_verify_checks", studio_next_verify_js("checks")),
            (
                "studio_next_verify_visibility",
                studio_next_verify_js("visibility"),
            ),
            ("studio_next_enabled", studio_next_enabled_js()),
            (
                "studio_click_publish_verify",
                studio_click_publish_verify_js(),
            ),
            (
                "studio_verify_upload_check",
                studio_verify_upload_check_js(),
            ),
            ("studio_evidence_diag", studio_evidence_diag_js()),
            ("blob_core", blob_core_js()),
            ("blob_inject_script", blob_inject_script()),
            (
                "download_blob",
                download_blob_js("blob:https://claude.ai/abc-123-def"),
            ),
            ("download_http", download_http_js()),
        ];
        assert!(!cases.is_empty());
        for (name, js) in &cases {
            assert!(!js.is_empty(), "template {} kosong", name);
            // Tiap template harus berupa IIFE yang tertutup.
            assert!(
                js.trim_start().starts_with("(function("),
                "template {} bukan IIFE",
                name
            );
            assert!(
                js.trim_end().ends_with(')') || js.trim_end().ends_with(';'),
                "template {} tidak ditutup ')' atau ';'",
                name
            );
            let path = dir.join(format!("{}.js", name));
            std::fs::write(&path, js).expect("tulis template gagal");
        }
        // Jejak token yang belum tersubstitusi = bug salin template.
        let all: String = cases.iter().map(|(_, j)| j.as_str()).collect();
        assert!(
            !all.contains("__SENZ_"),
            "masih ada token __SENZ_ yang belum tersubstitusi"
        );
    }

    #[test]
    fn template_memuat_penanda_kunci() {
        assert!(page_snapshot_js().contains("join('§')"));
        assert!(page_snapshot_js().contains("resets at ([0-9:]+ [AP]M)"));
        assert!(prompt_project_js("X").contains("toggle sidebar"));
        assert!(prompt_project_js("SSR").contains("\"SSR\""));
        assert!(prompt_fill_js("teks\nbaru").contains("teks\\nbaru"));
        assert!(prompt_verify_send_js("t", 2, 5).contains("(occ>2)||(turns>5)"));
        assert!(tts_diagnose_js().contains("Create new dialog"));
        assert!(tts_fill_js("voice", "v").contains("describe the voice style"));
        assert!(tts_fill_js("voice", "v").contains("setTimeout"));
        assert!(direct_record_js("f.webm").contains("\"f.webm\""));
        assert!(direct_record_js("f.webm").contains("dur>=0.5"));
        assert!(direct_record_js("f.webm").contains("metadata ok"));
        assert!(studio_button_js("click", "[\"create\"]", true).contains("ytcp-uploads-dialog"));
        assert!(studio_radio_js("[\"public\"]", true).contains("aria-checked"));
        assert!(studio_fill_js("title", "J").contains("'title'"));
        assert!(studio_dashboard_js().contains("Current subscribers"));
        assert!(studio_dashboard_js().contains("join('§')"));
        assert!(studio_videos_js().contains("\\/video\\/([A-Za-z0-9_-]{11})"));
        assert!(studio_next_verify_js("checks").contains("No issues found"));
        assert!(studio_next_verify_js("bogus").contains("Schedule"));
        assert!(blob_core_js().contains("__senzBlobCache"));
        assert!(blob_core_js().contains("senz-blob-data"));
        assert!(blob_core_js().contains("relay-reject"));
        assert!(blob_inject_script().contains("__senzTrapInstalled"));
        assert!(blob_inject_script().contains("var CORE="));
        assert!(download_blob_js("blob:https://x/y").contains("senz-get-blob"));
        assert!(download_blob_js("blob:https://x/y").contains("senzTryRecorder"));
        assert!(download_http_js().contains("SenzHttp"));
        assert!(download_blob_js("blob:https://x/y'z\\w").contains("blob:https://x/y\\'z\\\\w"));
    }

    #[test]
    fn studio_button_mode_dan_scope() {
        let click = studio_button_js("click", "[\"create\",\"buat\"]", false);
        assert!(click.contains("var root=document;"));
        assert!(click.contains("('click',[\"create\",\"buat\"])"));
        let rect = studio_button_js("rect", "[\"next\"]", true);
        assert!(rect.contains("var root=document.querySelector('ytcp-uploads-dialog')||document;"));
        assert!(rect.contains("mode==='rect'"));
    }

    #[test]
    fn direct_record_nama_dikutip_json() {
        let js = direct_record_js("a\"b.webm");
        assert!(js.contains("a\\\"b.webm"));
        let js2 = direct_record_js("a/b.webm");
        assert!(js2.contains("a\\/b.webm"));
    }
}

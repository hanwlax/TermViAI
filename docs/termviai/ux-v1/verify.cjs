// Run with Node from this directory. No installation or network access needed.
const fs = require("node:fs"), assert = require("node:assert/strict");
const read = p => fs.readFileSync(p, "utf8");
const rust = p => read("../../../termviai-gpui/src/"+p+".rs");
const source = rust("app/mod");
const make = new Function(read("icons.js")+"\n"+read("product.js")+"\nreturn termDesign")();
const handlers={};
const host = {dataset:{}, addEventListener(name,handler){handlers[name]=handler},querySelectorAll(){return []}};
const state = {platform:"macOS",theme:"Ink",scene:"home"};
const demo = make(host,state);
const ids = new Set(demo.entries.map(x=>x.id));
assert.equal(ids.size,demo.entries.length);
const enums = {
  Page:{Hosts:"hosts",Keychain:"keys",KnownHosts:"known",NewTab:"home",EmptyTabGroup:"blank",Terminal:"split",Monitor:"monitor",Forwarding:"ports"},
  FormKind:{Host:"edit",Key:"key",Identity:"identity",Group:"addgroup",RenameTabGroup:"groupname",RenameWorkspace:"workname",Settings:"settings",Rename:"name",Existing:"existing",Monitor:"addmon",MonitorReplace:"replace",Forward:"service",Auth:"auth"},
  MenuKind:{Remote:"remote",Pane:"panemenu",Saved:"savedmenu",SavedGroup:"templatemenu",AddCredential:"ka",Forward:"fm",Host:"hm",Group:"gm",Tab:"tabmenu",TabGroup:"groupmenu",AddHost:"ha",Monitor:"mm",MonitorInterval:"interval",MonitorGroup:"mg",MonitorSort:"sort"},
  Confirm:{EndRemote:"endremote",Host:"delhost",Group:"delgroup",Key:"delkey",Identity:"delid",Close:"persist",Quit:"quit",Stop:"stop",Forward:"delservice",RemoveMonitor:"remove"}
};
for(const [kind,bindings] of Object.entries(enums)){
 const block=source.split("pub enum "+kind+" {")[1].split("\n}")[0];
 const names=[...block.matchAll(/^    (\w+)/gm)].map(m=>m[1]);
 assert.deepEqual(names,Object.keys(bindings),kind);
 for(const id of Object.values(bindings))assert(ids.has(id),id);
 console.log(kind,names.length);
}
const palette = {}, css=read("product.css");
const raw=Array.from(css.matchAll(/--bg:#[\s\S]*?--aqua:#[0-9a-f]+;/g));
const themes = ["Ink","Navy","Light"];
const keys={bg:"bg",top:"rail",side:"rail",card:"surface",hover:"hover",elevated:"float",field:"well",code_bg:"well",terminal:"well",line:"line",border_strong:"edge",text:"fg",muted:"quiet",accent:"accent",soft:"selected",cta_bg:"solid",cta_text:"on",danger_text:"bad",danger_bg:"danger",green:"ok",amber:"warn",red:"bad",blue:"info",purple:"accent",icon_hover:"hover",input_selection:"selected"};
function lum(hex){
 return hex.slice(1).match(/../g).map(n=>parseInt(n,16)/255).reduce((l,c,i)=>l+[.2126,.7152,.0722][i]*(c<=.04045?c/12.92:((c+.055)/1.055)**2.4),.05);
}
function mix(a,b,fraction){
 return "#"+[1,3,5].map(i=>Math.round(parseInt(a.slice(i,i+2),16)*(1-fraction)+parseInt(b.slice(i,i+2),16)*fraction).toString(16).padStart(2,"0")).join("");
}
for(const [i,theme] of themes.entries()){
 const p=Object.fromEntries([...raw[i][0].matchAll(/--(\w+):(#[0-9a-f]{6});/g)].map(m=>[m[1],m[2]]));
 p.white="#ffffff";
 const panel=mix(p.rail,p.accent,.065);
 const active=mix(panel,p.accent,i===2?.12:.18);
 const popup=mix(mix(i===2?"#000000":p.white,p.float,.96),p.accent,.06);
 Object.assign(p,{panel,active,popup,keycap:mix(mix(p.bg,p.accent,.07),p.fg,.075)});
 const contrast={};
 for(const pair of ["fg/bg","sub/surface","quiet/surface","quiet/float","accent/selected","on/solid","ok/surface","warn/surface","bad/surface","sub/hover","white/danger","quiet/panel","accent/active","fg/keycap","sub/popup","quiet/popup"]){
  const [a,b]=pair.split("/").map(k=>lum(p[k]));
  contrast[pair]=+(Math.max(a,b)/Math.min(a,b)).toFixed(2);
  assert(contrast[pair]>=4.5,theme+pair);
 }
 const colors=Object.fromEntries(Object.entries(keys).map(([k,v])=>[k,p[v]]));
 Object.assign(colors,{cta_hover:mix(p.solid,p.on,.09),cta_pressed:mix(p.solid,p.on,.16),danger_hover:mix(p.danger,"#000000",.10),danger_border:p.danger});
 const fields=[...rust("theme").split("pub struct Colors {")[1].split("\n}")[0].matchAll(/pub (\w+):/g)].map(m=>m[1]);
 assert.deepEqual(Object.keys(colors).sort(),fields.sort());
 palette[theme]={Colors:colors,supplementary:{secondary:p.sub,aqua:p.aqua,scrim:i===2?"#15203861":"#0306119c"},contrast};
}
const tokens={
 units:"GPUI logical px",base:[1280,820],min:[780,520],
 shell:{top:48,sidebar:212,tabIdeal:210,tabH:34,tabGap:4,windowsReserve:138,trafficLightsBox:72},
 content:{max:1320,padding:[28,36,36,36],medium:24,small:18,gridGap:12,minCard:278,minService:380,breakpoints:[660,920]},
 typography:{family:"Roboto",mono:"JetBrains Mono",title:[26,34,700],dialog:[19,26,500],section:[16,24,500],body:[14,20,400],action:[13,20,500],caption:[12,18,400],label:[11,16,500],terminalDefault:[16,22,400]},
 controls:{button:36,compact:30,input:38,quick:50,iconHit:28,menuRow:34,sideRow:38,listRow:50,outline:1,focusRing:2,radius:[6,8,10,12,16]},
 terminal:{inset:6,split:6,header:36,footer:34,tray:49,padding:[12,14],focusBorder:1},
 overlay:{menu:240,confirm:460,process:540,host:560,picker:552,command:624,inspector:370},
 sidebar:{groups:"flex-1, scroll-y",tools:"bottom, fixed",footer:"bottom, fixed",compactHeight:560,compactRow:32,groupHeader:30},
 translucent:{chromeTint:[.09,0],sidebarTint:[.065,0,.03],activeTint:[.18,.085],lightActiveTint:[.12,.065],keycapFill:[.075,.035],keycapBorder:.15,keycapGap:4,keycapHeight:26,menuOpacity:.96,menuTint:[.06,0],terminalOpacity:1},
 motionMs:{hover:110,tabScroll:160,tray:180},palette
};
let count=0;
for(state.platform of ["macOS","Windows"])for(state.theme of themes)for(const x of demo.entries){
 demo.go(x.id); const html=host.innerHTML;
 assert(html.includes('class="shell"')&&!html.includes("undefined")&&!html.includes("NaN"),x.id);
 assert(!html.includes('stroke-linecap="round"></svg>'),x.id);
 for(const tag of ["div","button","span","svg","pre","label"]){
   assert.equal(html.split("<"+tag).length,html.split("</"+tag+">").length,x.id+" "+tag);
 }
 assert(html.includes('class="tab-groups"')&&html.indexOf('class="tab-groups"')<html.indexOf('class="rail-tools"'));
 assert(html.indexOf('class="rail-tools"')<html.indexOf('class="rail-footer"'));
 if(x.id==="manygroups")assert.equal(html.match(/class="groupno"/g).length,16);
 if(x.id==="nokeys"){
   assert.equal(html.match(/No saved credentials/g).length,1);
   assert(!/No saved (keys|identities)|<h2>(Keys|Identities)<.h2>/.test(html));
   assert(html.includes('data-go="newkey"')&&html.includes('data-go="newid"'));
   assert.equal(html.includes("save passwords"),state.platform==="macOS");
 }
 if(["onlykeys","onlyids","keys"].includes(x.id)){
   assert.equal(html.includes("<h2>Keys</h2>"),x.id!=="onlyids");
   assert.equal(html.includes("<h2>Identities</h2>"),x.id!=="onlykeys");
   assert(!html.includes("No saved"));
 }
 if(x.id==="shortcuts")assert(html.includes('data-keys="Ctrl + Shift + P"'));
 count++;
}
// Simulate just the template's delegated actions, without a browser or any real credentials.
function click(go){
 assert(host.innerHTML.includes('data-go="'+go+'"'),go);
 handlers.click({target:{matches:()=>false,closest:()=>({dataset:{go}})}});
}
for(const [action,label] of [["newkey","Add Key"],["newid","Add Identity"]]){
 demo.go("nokeys");
 click(action);
 assert(host.innerHTML.includes("<h2>"+label+"</h2>"));
 assert(!host.innerHTML.includes("No saved credentials"));
 assert(!host.innerHTML.includes("Platform SSH")&&!host.innerHTML.includes("Operations · ops"));
 click("nokeys");
 assert(host.innerHTML.includes("No saved credentials"));
}
demo.go("manygroups");
click("group-15");
assert(host.innerHTML.includes('data-go="group-15" class="navitem on"'));
new Function(read("index.html").split("<script>")[1].split("</script>")[0]);
for(const [name,data] of Object.entries({"tokens.json":tokens,"coverage.json":{enums,scenes:demo.entries}})){
 const result=JSON.stringify(data,null,2)+"\n";
 if(process.argv.includes("--write"))fs.writeFileSync(name,result);
 else assert.equal(result,read(name),name+" out of date");
}
console.log(ids.size+" scenes, "+count+" template renders, "+Object.values(palette).reduce((n,t)=>n+Object.keys(t.contrast).length,0)+" contrast pairs");

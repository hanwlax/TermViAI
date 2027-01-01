// Compare exported GPUI frames against the original HTML artboards. No browser or external packages required.
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict');
const geometry = require('./geometry.cjs');
const root = path.resolve(__dirname, '../../../termviai-gpui/target/ux-audit');
const {scenes} = require('./coverage.json');
const checks = {
 home:'Quick Connect|Tab groups|Saved workspaces|Recent connections|Browse hosts',
 first:'No saved connections yet|Browse hosts|!Recent connections', none:'No results for “studio-x”|Clear search|!Saved hosts',
 blank:'No tabs in this group|Open terminal',palette:'Command palette|Navigate|Esc',tablist:'Group tabs|Boreal|Enter Switch',
 tabmenu:'Rename Tab|Save Workspace|Close Tab',groupmenu:'Save Group|Rename Group|Close Group',
 savedmenu:'Rename|Delete',templatemenu:'Delete saved group',name:'Rename Tab|Name|Save',
 groupname:'Rename Tab Group|Name|Save',workname:'Rename Workspace|Name|Save',recovery:'Session restore disabled|Invalid split ratio',
 split:'atlas-api|boreal-db|edge-proxy|3 Online',local:'Local · PTY',ssh:'atlas-api|Connected · SSH',
 broadcast:'Send to|Select all|Broadcast to 2 terminals',zoom:'Zoomed (1/3) · Restore|!boreal-db',drag:'Split right',find:'Aa|1/',
 message:'Notifications 1|Clear notifications',error:'Error 1|Retry',panemenu:'Remote sessions|Detach session|Receive broadcast|End remote session',
 remote:'Attached ·|Resume ·',busy:'Session in use|Open ordinary SSH|Take over session',offline:'Connection interrupted|Reconnect|!Take over session',
 background:'Close tab|New Tab will stay open|Cancel',closegroup:'Close tab group|Operations · 3 tabs|Keep sessions',
 closepane:'Close terminal|Other panes will stay connected',waiting:'Waiting for remote session to end…|!Keep sessions',
 persist:'Close tab|Keep sessions|End session',blocked:'Keep sessions|Reconnect before ending|!End session',
 endremote:'End remote session|atlas-api · ops@10.24.8.12|End session',quit:'Close TermViAI|Exit TermViAI?',
 connecting:'Opening secure connection|Show logs',trust:'Verify SSH host|SHA256|Trust & Connect',
 changed:'SSH host key changed|Replace key & Connect',auth:'Authentication failed|Password|Connect & Save',
 challenge:'Additional authentication|Verification code|Continue',failed:'Connection unavailable|Hide logs|Retry node',
 hosts:'All hosts · 9|Ctrl + click|ops@10.24.8.12',folder:'East|Production|!studio-dev',multi:'Open 2 in a tab|Clear',
 ha:'New Host|New Group',hm:'Select host|Edit Host|Duplicate Host|Delete Host',gm:'Add Existing Hosts|Delete Group',
 newhost:'Add Host|Private key path|Host Chaining',edit:'Edit Host|jump-east → atlas-api|Private key path|expanded:Platform SSH',
 password:'Edit Host|Password|Username|!Private key path',useid:'Edit Host|Operations · ops|@credential-selection|expanded:Training|!Private key path',
 invalid:'Enter a port from 1 to 65535|Host Chaining',chain:'Host Chaining|Selected host|Destination|Clear chain',
 hop:'Add a Host|Add 1 host',addgroup:'Add Group|Name|Save',existing:'Add to Production|@host-picker-search|@host-choices|@icons/search.svg',
 delhost:'Delete Host|Open terminals will remain connected',delgroup:'Delete Group|move to the parent group',
 nohosts:'Your first connection starts here|Add host|!All hosts · 0',
 keys:'Keys|Identities|Platform SSH|Training',ka:'Add Key|Add Identity',key:'Edit Key|Private key path|Delete|Save',
 identity:'Edit Identity|Username|Password|Delete|Save',delkey:'Delete Key|The key file will not be deleted',
 delid:'Delete Identity|Remove this identity',nokeys:'No saved credentials|Add key|Add identity|!No saved keys|!No saved identities',
 known:'SHA256|10.24.8.12 · 22',noknown:'No trusted hosts yet',knownerr:'Could not read known hosts',
 monitor:'Every 5s|Group · All|NPU 7|HBM|AICore',table:'HOST|GROUP|SPEC|ACTIONS|59%',inspector:'NPU 0|End process|@inspect-command-0|@inspect-command-1|expanded:WORKING DIRECTORY|expanded:COMMAND',
 preview:'NPU 0 · 2 processes|Inspect processes',quick:'Open as Tab|orion-npu-01',mm:'Pause sampling|View connection|Remove monitor',
 interval:'Sampling interval|2 seconds|5 seconds|10 seconds',mg:'All|Compute',sort:'Default|HBM High → Low|AICore High → Low|Issues First',
 addmon:'Add to Monitor|Already in Monitor',replace:'Choose current host|Use host',problem:'Connection details|Choose host|Retry now|Open terminal',
 paused:'Paused|@monitor-pause-0|@termviai/play.svg|!End all NPU processes',stale:'Waiting for a fresh sample|Retry collection|!End all NPU processes',
 loading:'Waiting for the first sample|!End all NPU processes',nodevice:'No NPU resources detected|!End all NPU processes',
 stop:'End processes|SIGKILL|Working directory',remove:'Remove monitor|Saved host and terminal connections are kept',
 nomon:'Keep an eye on your hosts|Add hosts',ports:'All services|API preview|Model lab|Dev server|Stopped',
 fm:'Edit service|Connection details|Retry now|Delete service',service:'Add Service|Local port|Remote port|Save',
 editservice:'Edit Service|Local port|Remote port|Delete',detail:'Connection details|Connection timed out|Open terminal|Close details',
 delservice:'Delete Service|Stop the tunnel',lock:'Forwarding needs attention|Another instance is managing these services',
 noports:'No forwarding services yet|Add service|!All services',settings:'Appearance|Ink|Navy|Light|Enable NPU Monitor|Keyboard shortcuts',
 shortcuts:'Keyboard shortcuts|Restore defaults|Split right|Terminal clipboard',record:'Press a combination…|Press Esc to cancel recording.|Apply',
 conflict:'Ctrl + Shift + E|already assigned|Apply',manygroups:'Local tools|Archived|Commands|Settings',
 onlykeys:'Keys|Platform SSH|!Identities|!No saved credentials',onlyids:'Identities|Training|!Platform SSH|!No saved credentials'
};
assert.deepEqual(Object.keys(checks),scenes.map(s=>s.id));
const read = (folder,id) => {
 const file=path.join(root, folder,id);
 const png=fs.readFileSync(file+'.png');
 assert.equal(png.readUInt32BE(16),1280,id);assert.equal(png.readUInt32BE(20),820,id);
 return JSON.parse(fs.readFileSync(file+'.json'));
};
// These states have no surrounding panel to measure. The first marker is the heading.
const centeredStates=new Set(['first','none','blank','nohosts','nokeys','noknown','nomon','loading','nodevice','noports']);
// Stable, non-data-dependent controls. Dynamic text and menus are reported separately.
const targets={
 newhost:['auth-mode-0','auth-mode-1','auth-mode-2'],
 inspector:['end-card','end-process-0','end-process-1'],
 detail:['detail-terminal','detail-retry'],
 problem:['monitor-retry-state'],
 settings:['stepper-size','stepper-keepalive']
};
const results=scenes.map(scene=>{
 const {id}=scene, native=read('data',id), ref=read('design',id);
 assert.equal(ref.id,id);
 const labels=native.text.map(t=>t[0]).join('\n');
 const missing=checks[id].split('|').filter(t=>{
   if(t.startsWith('@'))return !native.controls.some(([,name])=>name===t.slice(1));
   if(t.startsWith('expanded:'))return !native.expanded?.some(([label])=>label.includes(t.slice(9)));
   return t.startsWith('!')?labels.includes(t.slice(1)):!labels.includes(t);
 });
 // A correctly sized glyph can still protrude from its field or overlap the footer.
 for(const [,key,x,y,w,h] of native.controls){
   if(key!=='toggle-mask'&&key!=='host-group-toggle')continue;
   const inside=native.controls.some(([,field,l,t,width,height])=>
     /^input-\d+$/.test(field)&&x>=l&&y>=t&&x+w<=l+width&&y+h<=t+height);
   if(!inside||w<28||h<28)missing.push(key+' · 点击区域过小或超出输入框');
 }
 if(id==='palette'){
   const list=native.controls.find(([,key])=>key==='palette-results');
   const footer=native.text.find(([label])=>label.includes('Navigate'));
   if(!list||!footer||list[5]>430||list[3]+list[5]>footer[2])missing.push('命令列表超出滚动区域');
 }
 const layout=geometry(ref,native);
 for(const key of targets[id]||[]){
   const pair=layout.controls.find(c=>c.target===key);
   if(!pair||pair.delta>2)missing.push(key+' · '+(pair?'位置或尺寸偏差 '+pair.delta+' px':'未匹配'));
 }
 if(centeredStates.has(id)){
   const title=checks[id].split('|')[0];
   const center=([,x,,width])=>x+width/2;
   const reference=ref.labels.find(([text])=>text===title);
   assert.ok(reference,`${id} missing reference heading: ${title}`);
   const expected=center(reference);
   // A second monitored host may have its own identical prompt below the viewport.
   const headings=native.text.filter(([text,,y,,height])=>text===title&&y>=0&&y+height<=820);
   if(!headings.length && !missing.includes(title))missing.push(title);
   for(const label of headings){
     const dy=label[2]+label[4]/2-reference[2]-reference[4]/2;
     if(Math.abs(dy)>2)missing.push(title+' · 纵向偏差 '+dy+' px');
     if(Math.abs(center(label)-expected)>1)missing.push(`${title} · 中心 x=${center(label)}，设计稿 x=${Math.round(expected)}`);
   }
 }
 const panels=ref.panels.filter(([kind,x,y,w,h])=>/^(top$|rail$|modal|pop|pane |box|tile |status$|toast|input quick|foot$)/.test(kind)&&y>=0&&y+h<=821&&w>0&&h>0);
 // GPUI records filled/bordered quads, not DOM nodes. Report the closest rectangle only as a candidate.
 const anchors=panels.map(([kind,...rect])=>{
   const dist=q=>Math.max(...q.map((v,i)=>Math.abs(v-rect[i])));
   const actual=native.quads.reduce((a,b)=>dist(a)<=dist(b)?a:b);
   return {kind,reference:rect.map(Math.round),candidate:actual.map(Math.round),delta:Math.round(dist(actual)*10)/10};
 });
 const note = {
   loading: '监控按主机分别显示等待提示。只检查画板内的标题。第二台主机的提示在滚动区域下方。',
   nodevice: '监控按主机分别显示无设备提示。只检查画板内的标题。第二台主机的提示在滚动区域下方。',
   tablist: '原生列表将新建标签放在已有终端之后，设计稿放在第三行。主机名与图标会跨行。',
   home: '主机分组沿用应用的字母排序。设计稿把 Production 放在最前。',
   hosts: '主机分组沿用应用的字母排序。设计稿把 Production 放在最前。',
   palette: '原生面板列出全部匹配结果，后续分区的位置随结果数量变化。',
   quick: '快速终端占据了监控列表的下半区。设计稿保留被覆盖的卡片，原生列表缩短可视区域并允许滚动。被遮住的卡片也计入下方统计。',
   panemenu: '原生菜单按当前分屏生成所有移动目标。这个布局比设计稿多一个 Place before edge-proxy 操作，菜单随之增高 34 px。'
 }[id] || '';
 return {...scene,checks:checks[id],missing,anchors,note,...layout};
});
const failed=results.filter(r=>r.missing.length),anchors=results.flatMap(r=>r.anchors);
console.log(results.length,'native/reference pairs,',failed.length,'with state or alignment errors,',anchors.filter(r=>r.delta<=1).length,'/',anchors.length,'reference rectangles have a candidate within 1 logical px');
for(const r of failed)console.log(r.id,r.missing);
fs.writeFileSync(path.join(root,'report.json'),JSON.stringify(results,null,2));
const template=fs.readFileSync(path.join(__dirname,'native-audit.html'),'utf8');
const report = template.replace('/*RESULTS*/[]',() => JSON.stringify(results).replaceAll('<','\\u003c'));
new (require('node:vm').Script)(report.split('<script>')[1].split('</script>')[0]);
fs.writeFileSync(path.join(root,'index.html'),report);
if(failed.length)process.exitCode=1;

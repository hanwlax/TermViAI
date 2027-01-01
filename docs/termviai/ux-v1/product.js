function termDesign(host, state, changed) {
 const S=state, H=[
 ['atlas-api','ops','10.24.8.12','SSH Key','Production'],['boreal-db','dba','10.24.8.24','Jump','Production'],['orion-npu-01','ml','10.32.0.41','Identity','Compute'],['orion-npu-02','ml','10.32.0.42','SSH Key','Compute'],['edge-proxy','ops','10.24.8.30','SSH Key','Production'],['studio-dev','dev','192.0.2.18','Password','Development'],['jump-east','ops','192.0.2.44','SSH Key','Production'],['build-runner','ci','10.12.3.10','Identity','Development'],['metrics','ops','10.24.8.19','SSH Key','Production']
 ], tools=[['hosts','server','Hosts'],['keys','key-round','Keychain'],['monitor','pulse','Monitor'],['ports','waypoints','Port Forwarding'],['known','shield','Known Hosts']], groups=['Operations','ML training','Sandbox'];
 const extra={pulse:'<path d="M2 12h5l3-9 4 18 3-9h5"/>',shield:'<path d="M12 2 3 6v5q0 7 9 11 9-4 9-11V6Z"/><path d="m8 12 3 3 5-6"/>',prompt:'<path d="m4 5 7 7-7 7m9-1h7"/>',stack:'<rect x="3" y="4" width="18" height="16" rx="3"/><path d="M11 4v16m0-8h10"/>',table:'<rect x="3" y="4" width="18" height="16" rx="3"/><path d="M3 10h18M3 15h18M10 4v16"/>',trash:'<path d="M3 6h18M9 6V3h6v3m-10 0 1 15h12l1-15M10 10v7m4-7v7"/>'};
 const I=(k,n=16)=>`<svg aria-hidden="true" width="${n}" height="${n}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round">${extra[k]||tvIcons[k]||''}</svg>`;
 const B=(label,act,cls='',icon='')=>`<button class="act ${cls}" data-go="${act}">${icon?I(icon):''}${label}</button>`,
 X=(k,a,t='',c='')=>`<button aria-label="${t||a}" class="ico ${c}" data-go="${a}">${I(k)}</button>`,
 more=(a)=>X('ellipsis',a,'More options'), close=(a='back')=>X('close',a,'Close','risk'),
 mark=(k,c='acc')=>`<span class="mark ${c}">${I(k,19)}</span>`, dot=(c='ok')=>`<i class="dot ${c}"></i>`,
 head=(t,buttons='')=>`<div class="title"><h1>${t}</h1><div class="row">${buttons}</div></div>`,
 sec=(t,tail='')=>`<div class="section"><h2>${t}</h2><span class="end"></span>${tail}</div>`,
 box=(v,cls='')=>`<div class="box ${cls}">${v}</div>`,
 search=(hint='Search hosts',value='')=>`<div class="input grow">${I('search',18)}<input aria-label="${hint}" data-filter placeholder="${hint}" value="${value}"></div>`,
 seg=(labels,actions,n=0)=>`<div class="seg">${labels.map((l,j)=>`<button class="${n===j?'on':''}" aria-pressed="${n===j}" data-go="${actions[j]}">${l}</button>`).join('')}</div>`,
 note=(str,c='warn')=>`<div class="note ${c}">${I(c==='blue'?'info':'triangle-alert',18)}<span>${str}</span></div>`,
 empty=(i,t,s,b='')=>`<div class="empty">${mark(i)}<h2>${t}</h2><p class="sub">${s}</p>${b}</div>`,
 row=(label,sub='',icon='server',c='acc')=>`${mark(icon,c)}<div class="grow stack"><h3 class="clip">${label}</h3>${sub?`<div class="small sub clip">${sub}</div>`:''}</div>`,
 list=(v)=>`<div class="list">${v}</div>`,
 saved=['Production watch','Training nodes','API & logs'], routes={};
 const scenes={
 '连接与导航':'home 新建标签|first 首次启动|none 搜索无匹配|blank 空标签组|palette 命令面板|tablist 标签溢出|tabmenu 标签菜单|groupmenu 标签组菜单|savedmenu 工作区菜单|templatemenu 已存组菜单|name 标签重命名|groupname 标签组重命名|workname 工作区重命名|recovery 恢复异常',
 '终端与会话':'split 多窗格|local 本地终端|ssh 远程终端|broadcast 广播成员|zoom 单窗格放大|drag 拖放预览|find 查找|message 系统消息|error 终端错误|panemenu 窗格菜单|remote 持久会话|busy 会话占用|offline 离线重连|background 关闭后台标签|closegroup 关闭标签组|closepane 关闭单个窗格|waiting 等待关闭|persist 保留或结束|blocked 离线会话关闭|endremote 结束远端|quit 退出应用',
 '连接与认证':'connecting 分跳连接|trust 首次信任|changed 指纹变化|auth 认证失败|challenge 二次验证|failed 连接错误与日志',
 '主机与凭据':'hosts 全部主机|folder 子分组|multi 多选|ha 新增菜单|hm 主机菜单|gm 分组菜单|newhost 添加主机|edit 编辑主机|password 密码认证|useid 身份认证|invalid 表单校验|chain 主机链|hop 添加跳板|addgroup 新建分组|existing 移入已有主机|delhost 删除主机|delgroup 删除分组|nohosts 无主机|keys 凭据库|ka 添加凭据|key 编辑私钥|identity 编辑身份|delkey 删除私钥引用|delid 删除身份|nokeys 无凭据|known 已信任主机|noknown 无记录|knownerr 读取失败',
 'NPU 监控':'monitor 卡片概览|table 表格概览|inspector 进程详情|preview 进程预览|quick 快速终端|mm 监控菜单|interval 采样周期|mg 分组筛选|sort 排序|addmon 添加监控|replace 替换主机|problem 连接详情|paused 暂停采样|stale 样本失效|loading 等待采样|nodevice 无设备|stop 结束进程|remove 移除监控|nomon 无监控',
 '端口转发':'ports 服务列表|fm 服务菜单|service 添加服务|editservice 编辑服务|detail 连接详情|delservice 删除服务|lock 独占锁冲突|noports 无服务',
 '偏好设置':'settings 设置|shortcuts 快捷键|record 录制按键|conflict 按键冲突',
 '布局检查':'manygroups 标签组溢出|onlykeys 仅有密钥|onlyids 仅有身份'
 };
 const entries=Object.entries(scenes).flatMap(([category,str])=>str.split('|').map(item=>{let [id,title]=item.split(' ');return {category,id,title}}));
 const bases={home:'workname first none recovery background savedmenu templatemenu blank',split:'manygroups groupname closegroup closepane waiting broadcast zoom drag find message error panemenu remote persist blocked endremote tablist tabmenu groupmenu name quit palette',ssh:'connecting trust changed auth challenge failed busy offline',hosts:'password useid multi folder ha hm gm newhost edit invalid chain hop addgroup existing delhost delgroup nohosts',keys:'onlykeys onlyids ka key identity delkey delid nokeys',known:'noknown knownerr',monitor:'stale table inspector preview quick mm interval mg sort addmon replace problem paused loading nodevice stop remove nomon',ports:'fm service editservice detail delservice lock noports',settings:'shortcuts record conflict'};
 for(let [p,ids] of Object.entries(bases)) for(let id of ids.split(' '))routes[id]=p;
 let id,page,context={},timer;
 const is=(...names)=>names.includes(id);
 function chrome(){
 const mac=S.platform==='macOS', first=is('first','blank'), only=is('blank'), active=page==='home'?'home':page;
 let tabs=first?(only?[]:[['home','New Tab']]):[['split','Production watch'],['local','Local terminal'],[page==='ssh'?'ssh':'home',page==='ssh'?'atlas-api':'New Tab']];
 if(S.closedLocal&&page!=='local'&&!is('background'))tabs=tabs.filter(t=>t[0]!=='local');
 const tab=(a,t)=>`<div class="tab ${a===active?'active':''}" data-menu="tabmenu"><button data-go="${a}">${a==='home'?I('plus',15):a==='local'?I('square-terminal'):dot(is('offline','failed','busy')?'warn':'ok')}<span class="clip">${t}</span></button>${a==='split'?X('radio','broadcast','Toggle group broadcast',is('broadcast')?'on':''):''}${close(a==='home'?'split':a==='local'?'background':'persist')}</div>`;
 const toggle=X('panel-left','collapse','Toggle sidebar');
 const top=`<div class="top"><div class="brand" style="${S.compact?'width:auto':''}">${mac?'<div class="lights"><i style="background:#ff6059"></i><i style="background:#ffbd44"></i><i style="background:#28c840"></i></div>':''}${S.compact?'':`<span class="logo">${I('prompt',20)}</span>TermViAI`}${!mac||S.compact?'<span class="end"></span>'+toggle:''}</div>${mac&&!S.compact?toggle:''}${is('tablist')?X('chevron-left','split'):''}${tabs.map(a=>tab(...a)).join('')}${is('tablist')?X('chevron-right','ssh'):''}${X('plus','home','New Tab')}<span class="grow"></span>${X('chevron-down','tablist','Group tabs')}${mac?'':`<div class="win">${X('window-minimize','noop','Minimize')+X('window-maximize','noop','Maximize')+X('window-close','quit','Close window','risk')}</div>`}</div>`;
 const sidebarGroups=is('first')?['Group 1']:is('manygroups')?
   [...groups,'Platform','Staging','Observability','East cluster','West cluster','Databases','Release','Automation','API gateways','Build agents','Research','Archived','Local tools']:groups;
 const nav=`<div class="rail">
   <div class="caps pair">Tab groups ${X('plus','blank','New tab group')}</div>
   <div class="tab-groups" role="group" aria-label="Tab groups">
    ${sidebarGroups.map((g,j)=>{
      const activeGroup=j===(only?2:context.groupIndex);
      const selected=tools.some(t=>t[0]===page)||page==='settings'?'current':'on';
      const count=is('first')?1:[is('tablist')?12:tabs.length,2,0][j]??(j%5+1);
      return `<button data-menu="groupmenu" data-go="${is('manygroups')?'group-'+j:['home','split','blank'][j]}" class="navitem ${activeGroup?selected:''}"><span class="groupno">${j+1}</span><span class="clip">${g}</span><span class="chip">${count}</span></button>`
    }).join('')}
   </div>
   <div class="rail-tools">
     <div class="caps row">Tools</div>
     ${tools.map(([a,k,t])=>`<button class="navitem ${a===page?'on':''}" data-go="${a}">${I(k,18)}${t}</button>`).join('')}
   </div>
   <div class="rail-footer">
     <button class="navitem" data-go="palette">${I('prompt',18)}Commands<kbd class="end">Ctrl ⇧ P</kbd></button>
     <button class="navitem ${page==='settings'?'on':''}" data-go="settings">${I('settings',18)}Settings</button>
   </div>
 </div>`;
 return top+`<div class="shell">${S.compact?'':nav}<div class="page">${content()}</div></div>${overlay()}`
 }
 const hostCard=(h,j)=>`<div data-item class="tile asset item ${context.selection.includes(j)?'picked':''}" data-menu="hm" data-index="${j}" data-go="host-${j}"><div class="row">${mark('server',j===2||j===3?'aqua':'acc')}<h3 class="grow clip">${h[0]}</h3>${j<2?dot():''}${context.selection.includes(j)?I('circle-check'):''}${more('hm')}</div><div class="pair"><span class="code sub clip">${h[1]}@${h[2]}</span><span class="chip">${h[3]}</span></div></div>`;
 const cards=(arr)=>`<div class="grid">${arr.map(h=>hostCard(h,H.indexOf(h))).join('')}</div>`;
 const recent=(h,j)=>`<div data-item class="listrow item" data-go="host-${j}"><span class="mut">${I('clock')}</span><b style="width:24%" class="clip">${h[0]}</b><span class="code grow sub clip">${h[1]}@${h[2]}</span><span class="chip">${h[3]}</span>${close('dismiss')}</div>`;
 function home(){
 if(is('blank'))return empty('layers','No tabs in this group','Open a terminal or drag a tab from another group.',B('Open terminal','home','primary','plus'));
 const intro=head('New Tab',B('Local terminal','local','','square-terminal'))+`<div class="input quick focus">${I('search',20)}<input data-filter aria-label="Quick connect" placeholder="Find a workspace, host or user@hostname" value="${is('none')?'studio-x':''}">${B('Quick Connect '+I('arrow-right'),'trust','primary')}</div>`;
 if(is('first'))return intro+empty('server','No saved connections yet','Start a local terminal or enter user@hostname above.',B('Browse hosts','nohosts','','server'));
 if(is('none'))return intro+empty('search','No results for “studio-x”','Try a different workspace, host or address.',B('Clear search','home'));
 return intro+sec('Tab groups')+`<div class="grid">${['Platform ops','Model training','Development'].map((t,j)=>`<div data-item data-menu="templatemenu" data-go="split" class="tile item">${row(t,[3,2,4][j]+' tabs  ·  '+[5,6,4][j]+' terminals','layers',['acc','aqua','blue'][j])}${more('templatemenu')}</div>`).join('')}</div>`+
 sec('Saved workspaces')+`<div class="grid">${saved.map((t,j)=>`<div data-item data-menu="savedmenu" data-go="split" class="tile item"><div class="mini ${['acc','aqua','blue'][j]}"><i></i><i></i>${j===1?'':'<i></i>'}</div><div class="stack grow"><h3 class="clip">${t}</h3><span class="small sub">${j===1?2:3} terminals</span></div>${more('savedmenu')}</div>`).join('')}</div>`+
 sec('Recent connections')+list(H.slice(0,3).map(recent).join(''))+sec('Saved hosts',B('Browse hosts '+I('arrow-right'),'hosts','flat tight acc'))+`<div class="groupbar">${['All · 9','Production · 5','Compute · 2','Development · 2'].map((s,j)=>B(s,'filter-'+j,(context.group===(j||null)?'on ':'flat ')+'tight')).join('')}<span class="grow"></span>${context.selection.length?B('Open '+context.selection.length+' in a tab','split','primary tight')+B('Clear','home','flat tight'):'<span class="mut small">Ctrl + click to select hosts</span>'}</div>`+cards(H.filter(h=>!context.group||h[4]===['','Production','Compute','Development'][context.group]))
 }
 function hosts(){
 const sel=context.selection.length;
 return head('Hosts',B('Add '+I('chevron-down'),'ha','primary','plus'))+`<div class="row wrap">${search('Search by host, address or group')}${sel?B('Open '+sel+' in a tab','split','primary','stack')+B('Clear','hosts','flat'):'<span class="small sub">Ctrl + click to select hosts</span>'}</div>`+
 (is('nohosts')?empty('server','Your first connection starts here','Save a host to reuse it in terminals, Monitor and Port Forwarding.',B('Add host','newhost','primary','plus')):
 `<div class="flow" style="margin:20px 0">${B('All hosts · 9','hosts',context.group==null?'on':'flat')}${is('folder','gm')?I('chevron-right')+B('Production · 5','gm','on','folder-open')+more('gm')+B('East · 2','folder','flat','folder'):['Production · 5','Compute · 2','Development · 2'].map((s,j)=>`<span class="line" data-menu="gm">${B(s,'filter-'+j,context.group===j?'on':'flat','folder')}</span>`).join('')}</div>`+cards(H.filter(h=>context.group==null||h[4]===['Production','Compute','Development'][context.group])))
 }
 function keys(){
 const mac=S.platform==='macOS';
 const source=context.origin||id;
 const noCredentials=source==='nokeys';
 const hint=mac?`<div class="line small mut key-note">${I('info',14)}This macOS build can’t save passwords.</div>`:'';
 const add=B('Add '+I('chevron-down'),'ka',noCredentials?'':'primary','plus');
 const title=head('Keychain',add);
 if(noCredentials&&!context.add)return title+`
   <div class="key-empty">
     <div class="key-art" aria-hidden="true"><span>${I('user',25)}</span><span>${I('key-round',28)}</span></div>
     <h2>No saved credentials</h2>
     <p class="sub">Add an SSH key or identity to reuse across hosts.</p>
     <div class="row">${B('Add key','newkey','primary','key-round')+B('Add identity','newid','','user')}</div>
     ${hint}
   </div>`;
 const sections=[
   ['Keys','key-round','key',noCredentials||source==='onlyids'?[]:['Platform SSH','Build agent']],
   ['Identities','user','identity',noCredentials||source==='onlykeys'?[]:['Operations','Training']]
 ];
 return title+sections.map(([t,k,a,items],j)=>{
   const edit=is(a,j?'delid':'delkey');
   const addHere=edit&&Boolean(context.add);
   if(!items.length&&!addHere)return '';
   const cards=(addHere?['',...items]:items).map((v,i)=>{
     if(!i&&edit)return box(`<h2>${context.add?'Add':'Edit'} ${j?'Identity':'Key'}</h2>
       ${field('Name',context.add?'':v)}${j?field('Username',context.add?'':'ops')+field('Password','','password')+hint:field('Private key path',context.add?'':keyPath())}
       <div class="row">${context.add?'':B('Delete',j?'delid':'delkey','flat danger')}<span class="grow"></span>${B('Cancel',context.origin||'keys','flat')+B('Save','keys','primary')}</div>`,'col picked');
     const itemIndex=i-Number(addHere);
     return `<div class="tile item" style="align-self:start" data-go="${a}">${row(v,j?'Username · '+['ops','ml'][itemIndex]:keyPath(itemIndex),k,j?'aqua':'acc')}${X('pencil',a,'Edit')}</div>`
   }).join('');
   return sec(t,`<span class="mut small">${items.length}</span>`)+`<div class="grid stretch">${cards}</div>`
 }).join('')+(!is('identity','delid')?hint:'')
 }
 function keyPath(i=0){return (S.platform==='macOS'?'~/.ssh/':'C:/Users/ops/.ssh/')+(i?'ci_ed25519':'id_ed25519')}
 const fp='SHA256:Qn9vM0B5hVJc8Wm4pRr2Tt6YdG7Fu3aLxXoA1Kz5NEs';
 function known(){
 return head('Known Hosts')+(is('knownerr')?note('Could not read known hosts · Permission denied','danger'):is('noknown')?empty('shield','No trusted hosts yet','Fingerprints appear here when you trust a host in a terminal.'):list(H.slice(0,6).map((h,j)=>`<div class="listrow" style="min-height:78px">${mark('shield','aqua')}<div class="stack grow"><b>${h[2]} · 22</b><span class="code sub" style="overflow-wrap:anywhere">${fp.slice(0,-2)+['Es','Rw','LY','Po','1E','ws'][j]}</span></div><span class="chip">ED25519</span>${X('trash','dismiss','Remove trusted host','risk')}</div>`).join('')))
 }
 const field=(t,v='',type='text',tail='')=>`<label class="field">${t}<span class="input"><input type="${type}" value="${v}" placeholder="${t}" autocomplete="off">${type==='password'?X('eye','eye','Show password'):tail}</span></label>`;
 const toggle=(t,on)=>`<div class="pair setting"><span>${t}</span><button class="toggle ${on?'on':''}" data-go="toggle" aria-pressed="${on}" aria-label="${t}"><i></i></button></div>`;
 const picker=(opts,selected=0)=>`<div class="input"><select style="width:100%;color:var(--fg)">${opts.map((x,j)=>`<option ${j===selected?'selected':''}>${x}</option>`).join('')}</select></div>`;
 function creds(){
 let a=context.auth;
 return `<div class="col"><div class="small sub">Authentication</div>${seg(['Password','SSH Key','Identity'],['auth-0','auth-1','auth-2'],a)}
 ${a===2?picker(['Operations · ops','Training · ml']):field('Username','ops')+(a===0?field('Password','','password'):seg(['Key path','Keychain'],['path','library'],+context.lib)+(context.lib?picker(['Platform SSH','Build agent']):field('Private key path',keyPath())))}
 ${a===0&&S.platform==='macOS'?note('Password storage is unavailable on this build.','blue'):''}</div>`
 }
 const route=(names=['This device','jump-east','atlas-api'])=>`<div class="flow small">${names.map((t,j)=>`${j?I('chevron-right',14):''}<span class="line ${j===names.length-1?'acc':'sub'}">${I(j===0?'square-terminal':j===1?'waypoints':'server')}${t}</span>`).join('')}</div>`;
 function login(){
 const title={trust:'Verify SSH host',changed:'SSH host key changed',auth:'Authentication failed',challenge:'Additional authentication',failed:'Connection unavailable',connecting:'Connecting…',offline:'Connection interrupted',busy:'Session in use'}[id];
 return `<div class="scroll" style="padding:30px">${box(`${route()}<div class="rule" style="margin:2px 0"></div><div class="row">${mark(is('connecting')?'loader-circle':is('trust')?'shield':'triangle-alert',is('connecting','trust')?'acc':'warn')}<div><h2>${title}</h2><div class="small sub">Hop 2 of 2 · ops@10.24.8.12:22</div></div></div>
 ${is('trust','changed')?note('Compare the fingerprint with one from a trusted source.',is('changed')?'danger':'blue')+`<div class="log code">ED25519<br>${fp}</div>`:is('auth')?creds():is('challenge')?field('Verification code','','password'):is('busy')?note('Another client is attached to this session.'):is('connecting')?'Opening secure connection…':note('SSH connection error · Connection timed out.','danger')}
 ${B((context.logs?'Hide':'Show')+' logs','logs','flat tight',context.logs?'chevron-up':'chevron-down')}
 ${context.logs?'<div class="log code">10:23:46  Connected to jump-east<br>10:23:46  Connecting to atlas-api<br>10:24:16  Connection timed out</div>':''}
 <div class="flow end">${is('busy')?B('Open ordinary SSH','ssh')+B('Take over session','ssh','primary'):(is('trust','changed')?B('Cancel','home','flat'):'')+(is('connecting')?'':B(({trust:'Trust & Connect',changed:'Replace key & Connect',auth:'Connect & Save',challenge:'Continue',failed:'Retry node'})[id]||'Reconnect','ssh',is('changed')?'red':'primary'))}</div>`,'col').replace('class="box','style="max-width:520px;margin:12px auto;gap:16px" class="box')}</div>`
 }
 const cursor='<span class="cursor"> </span>';
 const prompt=(name,path='~')=>`<span class="ok">ops@${name}</span><span class="mut">:</span><span class="blue">${path}</span>$ `;
 function terminal(){
 const single=page!=='split'||is('zoom'), broadcasting=context.members.length>0;
 const names=page==='local'?['Local terminal']:['atlas-api','boreal-db','edge-proxy'];
 const pane=(n)=>{
 const name=names[n], logs=['GET  /health      200    3ms','POST /v1/events   202   18ms','GET  /v1/users    200   21ms','GET  /health      200    2ms','GET  /v1/stats    200   15ms','POST /v1/events   202    8ms'];
 let code=page==='local'?(S.platform==='macOS'?'sh-3.2$ ':'PS C:/Users/ops&gt; ')+cursor:n===0?`${prompt(name,'~/api')}systemctl status api

<span class="ok">●</span> api.service - Atlas API
   Loaded: loaded (/etc/systemd/system/api.service)
   Active: <span class="ok">active (running)</span> since 09:12:34 UTC
 Main PID: 2471 (atlas)
    Tasks: 12
   Memory: 164.2M
   CGroup: /system.slice/api.service
           └─2471 /opt/atlas/bin/api

${prompt(name,'~/api')}tail -n 6 api.log

${logs.map((x,j)=>`<span class="mut">10:24:${10+j}</span>  <span class="aqua">INFO</span>  ${x}`).join('<br>')}

${prompt(name,'~/api')}${cursor}`:n===1?`${prompt(name)}df -h

<span class="blue">Filesystem   Size  Used Avail Use%  Mounted</span>
/dev/sda1    200G   89G  111G  45%  /
/dev/sdb1    1.8T  1.2T  600G  67%  /data
tmpfs         32G   12M   32G   1%  /run

${prompt(name)}`:`${prompt(name)}uptime
 10:24:16 up 42 days,  3:08,  2 users
 load average: <span class="ok">0.29, 0.31, 0.26</span>

${prompt(name)}ls /etc/nginx
<span class="blue">conf.d   modules   sites-enabled</span>
nginx.conf   mime.types   fastcgi_params

${prompt(name)}`;
 if(is('find')&&!n)code=code.replaceAll('api.','<span class="cursor">api</span>.');
 const connecting=page==='ssh'&&id!=='ssh';
 return `<div class="pane ${context.focus===n?'focused':''}" data-pane="${n}" data-menu="panemenu">
 <div class="row panehead"><span class="mut">${I('grip-vertical')}</span>${dot(connecting?'warn':'ok')}<b class="clip">${name}</b>${!n&&page!=='local'&&!connecting?'<span class="small sub smhide">Persistent</span>':''}<div class="grow"></div>
 ${n===0&&!connecting&&page!=='local'?X('bell','message','Notifications')+X('search','find','Find'):''}
 ${!single?X('radio','member-'+n,'Receive broadcast',context.members.includes(n)?'on':'')+X('maximize','zoom','Zoom pane'):''}${more('panemenu')+close(page==='local'?'background':n?'closepane':'persist')}</div>
 ${connecting?login():`<pre class="termtext">${code}</pre>`}
 ${!n&&is('find')?`<div class="pop row" style="right:12px;top:46px;flex-direction:row;gap:4px"><span class="input" style="width:104px"><input aria-label="Find" value="api"></span>${B('Aa','case','flat tight')}<span class="small sub">1 / 3</span>${X('chevron-up','prevhit')+X('chevron-down','nexthit')+close()}</div>`:''}
 ${n===2&&is('drag')?'<div class="target"><span class="chip">Split right</span></div>':''}</div>`
 };
 return `<div class="terminal"><div class="panes">${pane(0)}${single?'':`<div class="col grow" style="gap:6px;flex:0.91">${pane(1)+pane(2)}</div>`}</div>
 ${context.tray?`<div class="row tray"><span class="small sub">Send to</span>${names.map((t,j)=>B(t,'member-'+j,context.members.includes(j)?'tight on':'tight',context.members.includes(j)?'circle-check':'square-terminal')).join('')}<span class="grow"></span>${B(context.members.length===3?'Clear selection':'Select all','all','tight flat')}</div>`:''}
 <div class="row status">${single&&!is('zoom')?'':X('radio','all','Toggle broadcast')+B((broadcasting?'Broadcast to '+context.members.length+' terminals':'Broadcast off')+I(context.tray?'chevron-down':'chevron-up'),'tray',broadcasting?'warn tight flat':'tight flat')}
 ${is('zoom')?B('Zoomed (1/3) · Restore','split','tight on','minimize'):''}<span class="grow"></span>${dot(is('offline','busy','failed','auth','trust','changed','challenge','connecting')?'warn':'ok')}${single?(is('local')?'Local · PTY':is('ssh','zoom')?'Connected · SSH':is('auth','trust','changed','challenge','connecting')?'Connecting…':'Offline'):'3 online'}</div></div>`
 }
 function monitor(){
 const top=head('Monitor',B('Every '+context.seconds+'s','interval','','clock')+B('Add hosts','addmon','primary','plus'));
 if(is('nomon'))return top+empty('pulse','Keep an eye on your hosts','Add saved SSH hosts to view NPU memory, activity and processes.',B('Add hosts','addmon','primary','plus'));
 const bar=`<div class="flow">${B('Group · '+context.mg+' '+I('chevron-down'),'mg','tight','folder')+B(context.sort+' '+I('chevron-down'),'sort','tight','sort-descending')}<div class="grow"></div>${seg([I('layout-dashboard')+' Grid',I('table')+' Table'],['monitor','table'],+is('table'))}</div>`;
 const values=[78,54,64,43,89,67,23,50], cores=[54,76,88,24,30,54,6,12];
 const meter=(v,c)=>`<span class="meter ${c}"><i style="width:${v}%"></i></span>`;
 const metric=(title,v,c)=>`<div class="line small sub"><span style="width:42px">${title}</span>${meter(v,c)}<span style="width:32px;text-align:right">${v}%</span></div>`;
 const actions=X('square-terminal','quick','Open quick terminal')+X(is('paused')?'play':'pause',is('paused')?'monitor':'paused','Pause or resume')+more('mm');
 const die=(v,j)=>`<div class="tile item npu ${is('inspector','stop','preview')&&j===0?'picked':''}" data-go="inspector"><div class="pair"><b>NPU ${j}</b><span class="small mut">${[2,1,3,1][j%4]} procs</span></div>${metric('HBM',v,'acc')+metric('AICore',cores[j],'aqua')}<div class="small mut">Die 0 · ${Math.round(v*.64)} / 64 GB</div></div>`;
 const title=(j)=>`<div class="row wrap" data-menu="mm">${row('orion-npu-0'+(j+1),'8 NPU · 8 Die · 64 GB / Die','server','aqua')}${is('paused')?'<span class="warn small">Snapshot · paused</span>':is('loading','nodevice','problem','stale')?'':B('End all NPU processes','stop','tight flat risk')}${actions}</div>`;
 const summary=`<div class="flow small sub" style="margin:20px 0">${dot(is('paused','problem')?'warn':'ok')} 2 hosts · 16 NPUs · Avg HBM 59%<div class="grow"></div><span class="acc">● HBM</span><span class="aqua">● AICore</span></div>`;
 const block=(j)=>box(title(j)+(is('stale')?note('Waiting for a fresh sample. Process actions are unavailable.')+B('Retry collection','monitor'):is('loading')?empty('loader-circle','Waiting for the first sample','Connecting to the host and collecting NPU resources.'):is('nodevice')?empty('pulse','No NPU resources detected','The last sample did not report any NPU devices.'):is('problem')?note('Monitoring is temporarily disconnected.')+B('Retry now','monitor'):`<div class="metrics">${values.map((v,i)=>die(j?values[7-i]:v,i)).join('')}</div>`),'col');
 const table=list(['HOST','orion-npu-01','orion-npu-02'].map((t,j)=>`<div class="listrow ${j?'item':'caps'}" ${j?'data-go="inspector"':''}><span style="flex:1.3">${t}</span><span class="grow">${j?'Compute':'Group'}</span><span class="grow">${j?'8 × 64 GB':'Spec'}</span><span class="grow line">${j?meter(59,'acc')+'59%':'HBM'}</span><span class="grow line">${j?meter(43,'aqua')+'43%':'AICore'}</span><div class="line" style="width:96px">${j?actions:'Actions'}</div></div>`).join(''));
 const process=(j)=>`<div class="stack pad ${!j?'on':''}" style="border-radius:8px"><div class="pair"><b>PID ${j?8429:8112} · ml</b>${B('End process','stop','flat risk tight')}</div><div class="small sub">HBM ${j?12:38} GB · Die 0</div><div class="code sub log">python ${j?'eval':'train'}.py --model orion<br>/srv/models/orion</div></div>`;
 const inspector=box(`<div class="pair"><h2>NPU 0</h2>${close('monitor')}</div>${seg(['All','Die 0'],['die0','die1'],context.die)}<div class="small sub">HBM 50 / 64 GB · AICore 54%</div><div class="pair"><span class="caps">Processes (2)</span>${B(context.die?'End Die 0 tasks':'End all card tasks','stop','tight risk')}</div>${process(0)+process(1)}<p class="small mut">Ending a shared process affects every Die it occupies.</p>`,'col');
 return top+bar+summary+(is('table')?'<div class="scroll"><div class="m-table">'+table+'</div></div>':is('inspector','stop')?`<div class="row reflow stretch"><div class="col grow">${block(0).replace('class="metrics"','class="metrics" style="grid-template-columns:1fr 1fr"')}</div><div style="width:370px">${inspector}</div></div>`:`<div class="col">${block(0)}${is('loading','problem','nodevice','stale')?'':block(1)}</div>`)
 }
 function ports(){
 const top=head('Port Forwarding',B('Add Service','service','primary','plus'));
 if(is('noports'))return top+empty('waypoints','No forwarding services yet','Connect a remote port to a local service using a saved SSH host.',B('Add service','service','primary','plus'));
 const labels=['All services','Active','Needs attention','Stopped'];
 const tile=([t,h,r,l],j)=>{
 const n=context.services[j];
 return box(`<div class="row" data-menu="fm">${row(t,h,'waypoints',n===2?'warn':'acc')}${more('fm')}</div><div class="log code line">${h}:${r} <span class="acc">${I('arrow-right')}</span> 127.0.0.1:${l}</div><div class="pair"><span class="line small ${['','ok','warn','mut'][n]}">${dot('')}${['','Running','Needs attention','Stopped'][n]}</span>${B(['','Stop','Retry','Start'][n],'service-'+j,'tight',['','pause','refresh-cw','play'][n])}</div>`,'col')
 };
 return top+seg(labels,labels.map((_,j)=>'ports-'+j),context.filter)+(is('lock')?'<div style="margin-top:16px">'+note('Forwarding needs attention · Another instance is managing these services.','danger')+'</div>':'')+`<div class="grid" style="grid-template-columns:repeat(auto-fit,minmax(min(380px,100%),1fr));margin-top:20px">${[['API preview','atlas-api',8080,3000],['Model lab','orion-npu-01',8888,8888],['Metrics relay','metrics',9090,9090],['Dev server','studio-dev',4000,5173]].map((x,j)=>context.filter&&context.services[j]!==context.filter?'':tile(x,j)).join('')||'No matching services'}</div>`
 }
 const shortcuts=[['Switch to numbered tab','Ctrl + 1–9, 0'],['Switch to numbered tab group','Ctrl + Shift + 1–9, 0'],['Previous / next tab','Ctrl + Alt + ← / →'],['Previous / next tab group','Ctrl + Alt + ↑ / ↓'],['Command palette','Ctrl + Shift + P'],['Zoom focused pane','Ctrl + Shift + Z'],['Split right','Ctrl + Shift + D'],['Split down','Ctrl + Shift + E'],['Find in terminal','Ctrl + Shift + F'],['Focus adjacent terminal','Alt + ← / → / ↑ / ↓'],['Toggle focused terminal broadcast','Alt + B'],['Toggle terminal group broadcast','Ctrl + Alt + B'],['Copy terminal selection','Ctrl + Shift + C'],['Paste into terminal','Ctrl + Shift + V']];
 function settings(){
 if(!is('settings'))return head('Keyboard shortcuts',B('Cancel','settings','flat')+B('Save changes','settings','primary'))+`<div class="row">${search('Find an action or key combination')+B('Restore defaults','shortcuts','','refresh-cw')}</div>`+shortcuts.map(([t,k],i)=>({0:sec('Navigation'),5:sec('Terminal panes'),12:sec('Terminal clipboard')}[i]||'')+`<button data-go="record" class="listrow item binding" data-item data-keys="${k}" aria-label="${t}, ${k}">${t}<span class="line end">${k.split(" + ").map(key=>`<kbd>${key}</kbd>`).join("")}</span>${I('chevron-right')}</button>`).join('');
 const thumbs=[['Ink','#11141b','#b6a7ff'],['Navy','#0c1828','#84ccff'],['Light','#fafbfe','#6045bf']].map(([t,b,c])=>`<button data-go="theme-${t}" class="tile grow ${S.theme===t?'picked':''}" style="display:block;text-align:left;padding:10px"><span class="preview" style="background:${b};color:${c}"><i style="width:42%"></i><i style="width:78%;opacity:.45"></i><i style="width:60%;opacity:.65"></i></span><span class="pair" style="padding:10px 4px 2px">${t}${S.theme===t?I('circle-check'):''}</span></button>`).join('');
 const step=(t,n)=>`<div class="pair setting">${t}<div class="input">${X('minus','dec','Decrease')}<input aria-label="${t}" value="${n}" style="text-align:center">${X('plus','inc','Increase')}</div></div>`;
 return head('Settings',B('Cancel','home','flat')+B('Save','home','primary'))+sec('Appearance')+`<div class="row">${thumbs}</div><div class="row reflow" style="align-items:start;gap:18px"><div class="grow">${sec('Terminal')+box(`<div class="pair setting">Default local shell${S.platform==='macOS'?'<span class="code sub">/bin/sh</span>':picker(['PowerShell 5.1','PowerShell 7','CMD'])}</div>`+step('Font size (pt)',12)+toggle('Confirm before closing terminals',true)+toggle('Terminal bell sound',false))}</div><div class="grow">${sec('Connection')+box(step('SSH keepalive interval (seconds)',30)+'<p class="mut small">0 disables keepalive</p>')+sec('Monitoring')+box(toggle('Enable NPU Monitor',true))}</div></div><div class="tile item" data-go="shortcuts" style="margin-top:20px">${row('Keyboard shortcuts','Navigation, terminal panes and clipboard','settings-2')+I('chevron-right')}</div>`
 }
 function content(){
 if(['local','split','ssh'].includes(page))return terminal();
 return `<div class="content">${({home,hosts,keys,known,monitor,ports,settings})[page]()}<div class="empty" hidden data-nothing>No matching results</div></div>`
 }
 const modal=(t,body,tail='',w=520)=>`<div class="veil"><div role="dialog" aria-label="${t}" class="modal" style="width:${w}px"><div class="head pair"><h2>${t}</h2>${close()}</div><div class="body">${body}</div>${tail?`<div class="foot">${tail}</div>`:''}</div></div>`;
 const foot=(action,label='Save')=>B('Cancel','back','flat')+B(label,action,'primary');
 const pop=(body,pos='top:96px;right:36px',w=240)=>`<div class="pop" style="${pos};width:${w}px">${body}</div>`;
 const menus={
 ha:['New Host:newhost','New Group:addgroup'],hm:['Select host:multi','Edit Host:edit','Duplicate Host:duplicate','Delete Host:delhost'],gm:['Add Host:newhost','Add Existing Hosts:existing','Add Group:addgroup','Delete Group:delgroup'],
 ka:['Add Key:newkey','Add Identity:newid'],fm:['Edit service:editservice','Connection details:detail','Retry now:ports','Delete service:delservice'],
 mm:['Pause sampling:paused','View connection:problem','Remove monitor:remove'],interval:['2 seconds:sec-2','5 seconds:sec-5','10 seconds:sec-10'],
 mg:['All:mg-All','Compute:mg-Compute'],sort:['Default','HBM High → Low','HBM Low → High','AICore High → Low','Issues First'].map((t,j)=>t+':sort-'+j),
 savedmenu:['Rename:workname','Delete:home'],templatemenu:['Delete saved group:home'],groupmenu:['Save Group:saved','Rename Group:groupname','Close Group:closegroup'],
 tabmenu:['Rename Tab:name','Save Workspace:saved','Move tab right:split','Close Tab:persist'],
 panemenu:['Remote sessions:remote','Detach session:home','Detach to new tab:ssh','Place before boreal-db:drag','Join Local terminal:split','Receive broadcast:broadcast','End remote session:endremote'],
 remote:['Attached · atlas-api:noop','Resume · training:ssh','Resume · build:ssh']};
 const menusAt={hm:'top:260px;left:34%',gm:'top:225px;left:30%',fm:'top:248px;right:6%',mm:'top:292px;right:5%',mg:'top:168px;left:25%',sort:'top:168px;left:35%',interval:'top:118px;right:16%',groupmenu:'top:130px;left:65px',tabmenu:'top:44px;left:25%',savedmenu:'top:440px;left:35%',templatemenu:'top:286px;left:35%',panemenu:'top:90px;left:41%',remote:'top:90px;left:41%'};
 const confirms={
 closegroup:['Close tab group','Operations · 3 tabs','Keep the persistent session to reconnect later. Other terminals will close either way.','End session','blank'],
 closepane:['Close terminal','boreal-db','Running work on this terminal may be interrupted. Other panes will stay connected.','Close','split'],
 background:['Close tab','Local terminal','Running work may be interrupted. New Tab will stay open.','Close','home'],
 persist:['Close tab','Production watch · 3 terminals','End 1 persistent session? Other terminals in this tab close either way. Keep the remote session to reconnect later.','End session','home'],
 blocked:['Close tab','Production watch · 3 terminals','A persistent session is offline. Reconnect before ending it. Other terminals will close either way.','','home'],
 endremote:['End remote session','atlas-api · ops@10.24.8.12','Closing the remote PTY can interrupt running work and cannot be undone.','End session','home'],
 quit:['Close TermViAI','Exit TermViAI?','Persistent sessions will stay on the server. Other terminals will close.','Close','home'],
 delhost:['Delete Host','atlas-api','Open terminals will remain connected.','Delete','hosts'],
 delgroup:['Delete Group','Production','Hosts and child groups will move to the parent group.','Delete','hosts'],
 delkey:['Delete Key','Platform SSH','The key file will not be deleted.','Delete','keys'],delid:['Delete Identity','Operations','Remove this identity from Keychain?','Delete','keys'],
 stop:['End processes','orion-npu-01 · NPU 0','After 3 seconds, listed processes still using the NPU will be force stopped (SIGKILL).','End processes','monitor'],
 remove:['Remove monitor','orion-npu-01','Saved host and terminal connections are kept.','Remove','monitor'],delservice:['Delete Service','Model lab','Stop the tunnel and remove this service?','Delete','ports']
 };
 function overlay(){
 if(menus[id]){
 const items=menus[id].map(v=>{const [t,a]=v.split(':'),risk=/^(Delete|End |Remove|Close )/.test(t);
 const icon=risk?'trash':/^(Add|New)/.test(t)?'plus':/^(Edit|Rename)/.test(t)?'pencil':t.includes('broadcast')?'radio':t.includes('seconds')?'clock':t.includes('Duplicate')?'copy':'chevron-right';
 return `<button class="option ${risk?'danger':''}" data-go="${a}" ${a==='noop'?'disabled':''}>${I(icon)}${t}</button>`}).join('');
 return pop((is('interval')?'<div class="pad small sub">Sampling interval · All hosts</div>':'')+items,menusAt[id])
 }
 if(is('waiting'))return modal('Close tab',note('Waiting for remote session to end…','blue'),'',460);
 if(confirms[id]){
 const [t,n,s,a,d]=confirms[id];
 return modal(t,`<div class="row">${mark('triangle-alert','warn')}<h2>${n}</h2></div><p class="sub">${s}</p>`+(is('stop')?'<div class="code log">PID 8112 · python train.py --model orion<br>Working directory · /srv/models/orion<br><br>PID 8429 · python eval.py --model orion<br>Working directory · /srv/models/orion</div>':''),B('Cancel','back','flat')+(is('persist','blocked','closegroup')?B('Keep sessions','home'):'')+(a?B(a,d,'red'):''),is('stop')?540:460)
 }
 if(is('palette','tablist')){
 const tabs=is('tablist');
 const entries=tabs?['Production watch','Local terminal','New Tab','Training nodes','API & logs','Build runner','Metrics','Jump east','Atlas','Proxy','Studio','Boreal']:H.slice(0,3).map(h=>h[0]).concat(['Production watch','API & logs','Local terminal','Settings']);
 const results=entries.map((t,j)=>`${tabs?'':({0:'<div class="caps">Hosts</div>',3:'<div class="caps">Open tabs</div>',4:'<div class="caps">Saved workspaces</div>',5:'<div class="caps">Tools & actions</div>'}[j]||'')}<div data-item class="listrow item ${j===0?'on':''}" data-go="${t==='Settings'?'settings':t==='Local terminal'?'local':t==='New Tab'?'home':!tabs&&j<3?'ssh':'split'}">${I(tabs?'square-terminal':j<3?'server':'layers')}<b>${t}</b><span class="grow sub small">${!tabs&&j<3?H[j][1]+'@'+H[j][2]:tabs&&j===0?'Current':''}</span>${tabs?close('persist'):j===0?'<span class="small">↵ New Tab　⇧↵ Split</span>':''}</div>`).join('');
 const body=search(tabs?'Search tabs':'Search hosts, tabs, workspaces or actions…')+`<div class="scroll stack" style="max-height:430px">${results}</div><p class="small mut">↑ ↓ Navigate　 Enter ${tabs?'Switch':'Open'}　 Esc Close</p>`;
 return tabs?pop('<div class="col pad"><h2>Group tabs</h2>'+body+'</div>','top:46px;right:12px',414):modal('Command palette',body,'',624)
 }
 if(is('edit','password','useid','newhost','invalid'))return modal(is('newhost')?'Add Host':'Edit Host',`<div class="row">${field('Label',is('newhost')?'':'atlas-api')+field('Group','Production','text',I('chevron-down'))}</div><div class="row">${field('Address',is('newhost')?'':'10.24.8.12')}<div style="width:100px">${field('Port',is('invalid')?'99999':'22')}</div></div>${is('invalid')?note('Port must be 1–65535','danger'):''}<div data-go="chain" class="tile item">${row('Host Chaining',is('newhost')?'Direct connection':'This device → jump-east → atlas-api','waypoints')+I('chevron-right')}</div>${creds()}`,foot('hosts'),560);
 if(is('chain'))return modal('Host Chaining','<p class="sub">Select saved hosts in connection order.</p>'+route()+list(`<div class="listrow">${row('jump-east','Selected host · 192.0.2.44')+close('dismiss')}</div><div class="listrow">${row('atlas-api','Destination · 10.24.8.12','server','aqua')}</div>`)+B('Add a Host','hop','','plus'),B('Clear chain','edit','flat')+'<span class="grow"></span>'+foot('edit'));
 if(is('existing','replace','addmon','hop','service','editservice')){
 const f=is('service','editservice'), label={existing:'Add to Production',replace:'Choose current host',addmon:'Add to Monitor',hop:'Add a Host',service:'Add Service',editservice:'Edit Service'}[id];
 const choices=list(H.filter(h=>is('existing')?h[4]!=='Production':!is('addmon')||h[4]!=='Compute').map((h,j)=>`<div class="listrow item ${j===0?'on':''}" data-item data-go="pick">${row(h[0],h[1]+'@'+h[2]+' · '+h[4])}${j===0?I('check'):''}</div>`).join(''));
 return modal(label,(f?field('Service name',is('editservice')?'Model lab':'')+`<div class="row">${field('Remote port','8888')+field('Local port','8888')}</div><div class="code log">atlas-api:8888 → This computer · 127.0.0.1:8888</div><div>${toggle('Allow network access to remote port',false)+toggle('Automatically reconnect',true)}</div>`:is('existing')?note('Selecting hosts moves them out of their current group.','blue'):is('replace')?note('Only this monitor’s host reference will change.','blue'):'')+search()+`<div class="scroll" style="max-height:${f?150:300}px">${choices}</div>`+(is('addmon')?B('Already in Monitor · 2','added','flat tight','chevron-down'):''),foot(f?'ports':is('hop')?'chain':page,f?'Save':is('replace')?'Use host':'Add 1 host'),552)
 }
 if(is('name','groupname','workname','addgroup'))return modal(({name:'Rename Tab',groupname:'Rename Tab Group',workname:'Rename Workspace',addgroup:'Add Group'})[id],field('Name',is('addgroup')?'':is('groupname')?'Operations':'Production watch'),foot(page),400);
 if(is('message','error'))return pop(`<div class="col pad"><div class="pair"><h2>atlas-api · Messages</h2>${close()}</div>${seg(['Notifications 1','Error 1'],['message','error'],+is('error'))}${is('message')?'<span class="small sub">Broadcast from ops · 10:24</span><p>Maintenance begins at 11:00 UTC.</p>'+B('View original','raw','flat tight','chevron-down'):'<p class="danger">Terminal error</p><div class="log code">Could not save changes. The saved host has changed.</div>'+B('Retry','ssh')}<div class="pair small mut">Select text · Ctrl+C ${is('message')?B('Clear notifications','split','flat tight'):''}</div></div>`,'top:90px;left:32%',374);
 if(is('problem','detail'))return modal('Connection details',row(is('detail')?'Model lab':'orion-npu-01','ml@10.32.0.41 · 22','wifi-off','warn')+note('This host needs your attention.')+'<p class="sub">Last connection attempt · 18s ago</p><div class="code log">Authentication failed · Saved host reference is unavailable.</div>'+B('Choose host',is('detail')?'editservice':'replace','','server'),B('Close details',page,'flat')+B('Open terminal','auth','','square-terminal')+B('Retry now',page,'primary'));
 if(is('preview'))return pop('<div class="col pad"><h3>NPU 0 · 2 processes</h3><span class="code">ml · PID 8112 · 38 GB<br>ml · PID 8429 · 12 GB</span>'+B('Inspect processes','inspector','tight')+'</div>','top:400px;left:30%',280);
 if(is('quick'))return `<div class="pop" style="bottom:0;left:${S.compact?0:212}px;right:0;height:328px;padding:0"><div class="row panehead">${I('square-terminal')} orion-npu-01 ${dot()}<div class="grow"></div>${B('Open as Tab','ssh','tight')+close()}</div><pre class="termtext" style="background:var(--well)">ml@orion-npu-01:~$ ${cursor}</pre></div>`;
 if(is('record','conflict'))return modal('Split right','<div class="log code">'+(is('record')?'Press a combination…':'Ctrl + Shift + E')+'</div>'+(is('record')?'<span class="small sub">Press Esc to cancel recording.</span>':note('Already assigned to Split down.','danger')),foot('shortcuts','Apply'),420);
 if(is('recovery'))return '<div class="toast">'+I('triangle-alert')+'Session restore disabled. Previous file preserved · Invalid split ratio.</div>';
 return ''
 }
 function draw(){
 host.dataset.theme=S.theme;
 const keep=host.querySelector?.('.page')?.scrollTop||0;
 const groupOffset=host.querySelector?.('.tab-groups')?.scrollTop||0;
 host.innerHTML=chrome();
 const groupList=host.querySelector?.('.tab-groups');
 if(context.retain&&groupList)groupList.scrollTop=groupOffset;
 if(host.querySelector&&context.retain)host.querySelector('.page').scrollTop=keep;
 context.retain=true;
 const floating=host.querySelector?.(':scope > .pop');
 if(floating&&floating.offsetTop+floating.offsetHeight>host.clientHeight-10)floating.style.top=Math.max(10,host.clientHeight-10-floating.offsetHeight)+'px';
 host.querySelectorAll('.item[data-go]').forEach(el=>{if(el.tagName!=='BUTTON'){el.setAttribute('role','button');el.tabIndex=0}});
 if(changed)changed(id);
 }
 function go(next){
 if(!entries.some(e=>e.id===next))next='home';
 if(next==='local'||next==='background')S.closedLocal=false;
 id=next;page=routes[id]||id;S.scene=id;
 context={groupIndex:0,selection:is('multi')?[0,1]:[],group:is('gm','folder')?0:null,focus:0,auth:is('auth','password')?0:is('useid')?2:1,lib:false,logs:is('failed'),members:is('broadcast')?[0,1]:[],tray:is('broadcast'),die:0,filter:0,services:[1,2,1,3],seconds:5,mg:'All',sort:'Default'};
 draw()
 }
 function back(){
 if(context.origin)return go(context.origin==='ka'?'keys':context.origin);
 const parent={chain:'edit',hop:'chain',stop:'inspector',record:'shortcuts',conflict:'shortcuts',remote:'panemenu',delkey:'key',delid:'identity',delgroup:'folder',replace:'problem'};
 go(parent[id]||routes[id]||'home')
 }
 function act(a,el,e={}){
 const [op,value]=a.split('-'), j=Number(value);
 if(menus[a]&&el){
  const bounds=host.getBoundingClientRect(), anchor=el.getBoundingClientRect(), ratio=bounds.width/host.clientWidth;
  const scroll=host.querySelector('.page').scrollTop;
  const origin=id;go(a);if(a==='ka'){context.origin=origin;draw()}host.querySelector('.page').scrollTop=scroll;
  const menu=host.querySelector(':scope > .pop');
  if(menu){
    const x=(anchor.right-bounds.left)/ratio-menu.offsetWidth;
    const y=(anchor.bottom-bounds.top)/ratio+5;
    Object.assign(menu.style,{left:Math.max(8,Math.min(host.clientWidth-menu.offsetWidth-8,x))+'px',right:'auto',top:Math.max(8,Math.min(host.clientHeight-menu.offsetHeight-8,y))+'px'});
  }
  return;
 }
 if(op==='group'&&is('manygroups')){context.groupIndex=j;draw();return}
 if(op==='host'&&(e.ctrlKey||e.metaKey)||op==='member'){
 let arr=op==='host'?context.selection:context.members;
 arr.includes(j)?arr.splice(arr.indexOf(j),1):arr.push(j);draw();return
 }
 if(op==='host')return go('ssh');
 if(op==='filter'){if(!j&&page==='hosts')return go('folder');context.group=page==='home'&&!j?null:j;context.selection=[];draw();return}
 if(op==='theme'){S.theme=value;draw();return}
 if(op==='auth'&&value){context.auth=j;draw();return}
 if(op==='ports'&&value){context.filter=j;draw();return}
 if(op==='service'&&value){context.services[j]=context.services[j]===1?3:1;draw();return}
 if(['sec','mg','sort'].includes(op)&&value){go('monitor');if(op==='sec')context.seconds=j;if(op==='mg')context.mg=value;if(op==='sort')context.sort=menus.sort[j].split(':')[0];draw();return}
 switch(a){
 case 'back':return back();
 case 'home':if(id==='background')S.closedLocal=true;return go('home');
 case 'local':S.closedLocal=false;return go('local');
 case 'noop':return;
 case 'collapse':S.compact=!S.compact;break;
 case 'all':context.members=context.members.length===3?[]:[0,1,2];break;
 case 'tray':context.tray=!context.tray;break;
 case 'logs':context.logs=!context.logs;break;
 case 'library':case 'path':context.lib=a==='library';break;
 case 'die0':case 'die1':context.die=+(a==='die1');break;
 case 'newkey':case 'newid':{
  const origin=context.origin||(id==='ka'?'keys':id);
  go(a==='newkey'?'key':'identity');context.add=true;context.origin=origin;break
 }
 case 'dismiss':el.closest('.listrow').remove();return;
 case 'eye':{let input=el.previousElementSibling;input.type=input.type==='password'?'text':'password';el.innerHTML=I(input.type==='password'?'eye':'eye-off');return}
 case 'toggle':case 'case':el.setAttribute('aria-pressed',el.classList.toggle('on'));return;
 case 'pick':{el.classList.toggle('on');el.querySelector(':scope > svg')?.remove();if(el.classList.contains('on'))el.insertAdjacentHTML('beforeend',I('check'));const n=host.querySelectorAll('[data-go="pick"].on').length;let button=host.querySelector('.foot .primary');if(button.textContent.startsWith('Add'))button.textContent='Add '+n+' host'+(n===1?'':'s');return}
 case 'dec':case 'inc':{const f=el.parentNode.querySelector('input');f.value=Math.max(0,+f.value+(a==='inc'?1:-1));return}
 case 'saved':case 'duplicate':go(page);host.insertAdjacentHTML('beforeend','<div class="toast">'+I('check')+(a==='saved'?'Saved':'Host duplicated')+'</div>');clearTimeout(timer);timer=setTimeout(()=>host.querySelector('.toast')?.remove(),1800);return;
 case 'added':case 'raw':if(el.nextElementSibling?.classList.contains('log'))el.nextElementSibling.remove();else el.insertAdjacentHTML('afterend','<div class="log code">'+(a==='raw'?'Broadcast message from ops<br>Maintenance begins at 11:00 UTC.':'orion-npu-01 · Added<br>orion-npu-02 · Added')+'</div>');return;
 case 'prevhit':case 'nexthit':{let count=el.parentNode.querySelector('.small');count.textContent=(1+(Number(count.textContent[0])+(a==='prevhit'?1:0))%3)+' / 3';return}
 default:return go(a)
 }
 draw()
 }
 host.addEventListener('click',e=>{
 const el=e.target.closest('[data-go]');
 if(e.target.matches('.veil')||menus[id]&&!e.target.closest('.pop'))return back();
 if(el)return act(el.dataset.go,el,e);
 const pane=e.target.closest('[data-pane]');
 if(pane){context.focus=+pane.dataset.pane;host.querySelectorAll('.pane').forEach(p=>p.classList.toggle('focused',pane===p))}
 });
 host.addEventListener('contextmenu',e=>{const el=e.target.closest('[data-menu]');if(el){e.preventDefault();go(el.dataset.menu)}});
 host.addEventListener('dblclick',e=>{if(e.target.closest('.panehead')&&!e.target.closest('button'))go(is('zoom')?'split':'zoom')});
 host.addEventListener('input',e=>{
 if(!e.target.hasAttribute('data-filter'))return;
 context.selection=[];
 const scope=e.target.closest('.modal,.pop,.content'),q=e.target.value.trim().toLowerCase();
 let visible=0;
 scope.querySelectorAll('[data-item]').forEach(el=>{el.hidden=!(el.textContent+" "+(el.dataset.keys||"")).toLowerCase().includes(q);if(!el.hidden)visible++});
 scope.querySelectorAll('.section').forEach(h=>h.hidden=!h.nextElementSibling?.querySelector('[data-item]:not([hidden])'));
 const empty=scope.querySelector('[data-nothing]');if(empty)empty.hidden=visible>0||!q;
 });
 host.addEventListener('keydown',e=>{
 if(e.key==='Escape'){e.preventDefault();back();return}
 if(e.ctrlKey&&e.shiftKey&&['p','z','f','d','e'].includes(e.key.toLowerCase())){e.preventDefault();go(({p:'palette',z:'zoom',f:'find',d:'split',e:'split'})[e.key.toLowerCase()]);return}
 if(is('palette','tablist')&&['ArrowUp','ArrowDown','Enter'].includes(e.key)){
  const rows=[...host.querySelectorAll('.modal [data-item]:not([hidden]),.pop [data-item]:not([hidden])')];
  if(!rows.length)return;
  const i=rows.findIndex(e=>e.classList.contains('on'));
  if(e.key==='Enter'){e.preventDefault();if(e.shiftKey&&is('palette'))go('split');else rows[Math.max(i,0)].click();return}
  e.stopPropagation();e.preventDefault();
  const row=rows[(i+(e.key==='ArrowDown'?1:-1)+rows.length)%rows.length];
  rows.forEach(x=>x.classList.toggle('on',x===row));row.scrollIntoView({block:'nearest'});return;
 }
 if(e.key==='Enter'){
 if(e.target.hasAttribute('data-filter')&&page==='home')return go('trust');
 if(context.selection.length)return go('split');
 if(e.target.matches('.item[role=button]'))e.target.click()
 }
 });
 go(S.scene);
 return {go,draw,entries}
}

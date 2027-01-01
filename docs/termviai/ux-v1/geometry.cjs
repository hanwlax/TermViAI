// Compare logical pixels. A label can occupy the entire flex row in GPUI, so
// use its start and centre line, never its allocated width as the glyph width.
const normalize = s => s.toLowerCase().replace(/\s+/g,' ').trim();
const cx = r => r[0] + r[2]/2, cy = r => r[1] + r[3]/2;
const visible = ([x,y,w,h]) => x>=0 && y>=0 && x+w<=1281 && y+h<=821 && w>0 && h>0;
const inside = (r,x,y) => x>=r[0]-1 && x<=r[0]+r[2]+1 && y>=r[1]-1 && y<=r[1]+r[3]+1;
const round = n => Math.round(n*10)/10;
const icon = path => {
 const name=path.split('/').pop().replace(/\.svg$/,'');
 return ({grip:'grip-vertical',broadcast:'radio',key:'key-round',reconnect:'refresh-cw',redo:'refresh-cw',maximize2:'maximize',delete:'trash'})[name]||name;
};
function geometry(ref,native) {
 const controls=[],unmatched=[],gaps=[];
 const ids=[],icons=[],used=new Set(), text=native.text.map(([label,...r])=>({label:normalize(label),r}));
 for(const [type,name,...r] of native.controls){
   if(!visible(r))continue;
   if(type==='svg')icons.push({name:icon(name),r});
   else if(!['label','input-state','root','window-backdrop'].includes(name))ids.push({name,r});
 }
 let parentId;
 const record=(kind,name,refBox,match,scope)=>{
   if(!match){unmatched.push({kind,name,ref:refBox.map(round),scope});return;}
   used.add(match);
   const r=match.r;
   const diff=kind==='文字'?[r[0]-refBox[0],cy(r)-cy(refBox)]:r.map((v,i)=>v-refBox[i]);
   controls.push({kind,name,scope,parentId,ref:refBox.map(round),actual:r.map(round),diff:diff.map(round),
     delta:round(Math.max(...diff.map(Math.abs))),target:match.name});
 };
 const nearest=(target,options,limit,label=false)=>{
   let best,score=limit;
   for(const c of options){
     if(used.has(c))continue;
     const dr=c.r;
     const d=label?Math.hypot(dr[0]-target[0],cy(dr)-cy(target)):
       Math.hypot(cx(dr)-cx(target),cy(dr)-cy(target),dr[2]-target[2],dr[3]-target[3]);
     if(d<score){score=d;best=c;}
   }
   return best;
 };
 for(const [s,...r] of ref.labels){
   if(!visible(r)||s.length<2)continue;
   const n=normalize(s);
   const options=text.filter(t=>t.label===n);
   if(!options.length)continue;
   const match=nearest(r,options,180,true);
   if(match) record('文字',s,r,match,r[1]<48?'top':r[0]<212?'rail':'body');
 }
 const inputs=ids.filter(c=>/^(input-\d+|credential-selection|stepper-\w+)$/.test(c.name));
 const boxes=native.quads.filter(visible).map(r=>({name:'surface',r}));
 for(const [cls,label,x,y,w,h,scope,action,parent] of ref.controls){
   parentId=parent;
   const r=[x,y,w,h];
   if(!visible(r))continue;
   const k=cls.trim().split(' ')[0],name=label.split('\n')[0];
   if(k==='svg'){
     record('图标',name,r,nearest(r,icons.filter(v=>v.name===icon(name)),64),scope);
   }else if(k==='input'){
     const field=nearest(r,inputs.filter(v=>v.name.startsWith('stepper-')),16)||nearest(r,inputs.filter(v=>inside(r,cx(v.r),cy(v.r))),280)||nearest(r,inputs,110);
     // Composite search bars place a smaller text input inside a bordered field.
     const frame=boxes.filter(b=>field&&inside(b.r,cx(field.r),cy(field.r))&&b.r[2]>=field.r[2]&&b.r[3]>=field.r[3]);
     record('输入框',name||'Input',r,field?.name.startsWith('stepper-')?field:nearest(r,frame,15)||field,scope);
   }else if(k==='panehead'||k==='tab'){
     const re=k==='tab'?/^(tab-\d+|new-tab-title)$/:/^pane-header-/;
     record('栏',name,r,nearest(r,ids.filter(v=>re.test(v.name)),48),scope);
   }else if(k==='tile'&&action?.startsWith('theme-')){
     record('按钮',name,r,nearest(r,ids.filter(v=>v.name===action.slice(6)),150),scope);
   }else if(k==='option'&&/^(Attached|Resume) · /.test(name)){
     // Labels end in the live ticket ID. Compare the menu row with the same action.
     const prefix=normalize(name).split(' · ')[0]+' · ';
     const options=ids.filter(v=>v.name.startsWith('menu-action-')&&
       text.some(t=>t.label.startsWith(prefix)&&inside(v.r,cx(t.r),cy(t.r))));
     record('按钮',name,r,nearest(r,options,150),scope);
   }else if(k==='toggle'){
     record('开关',name,r,nearest(r,ids.filter(v=>v.name==='toggle-'+name),100),scope);
   }else if(k==='ico'){
     const svg=ref.controls.find(([t,_,a,b,c,d])=>t==='svg'&&inside(r,a+c/2,b+d/2));
     const rendered=svg?nearest(svg.slice(2,6),icons.filter(v=>v.name===icon(svg[1])),60):null;
     const options=ids.filter(v=>v.r[2]<=44&&v.r[3]<=44&&rendered&&inside(v.r,cx(rendered.r),cy(rendered.r)));
     record('图标按钮',name,r,nearest(r,options,60),scope);
   }else if(action && name && !(scope==='top'&&k==='button')){
     const words=normalize(label);
     const labels=text.filter(v=>v.label&&(v.label===words||words.startsWith(v.label+' ')||words.startsWith(v.label+',')||v.label===normalize(name)));
     // A group can be in another position when the host store sorts by name.
     const group=ids.find(v=>v.name.startsWith('group-pill-')&&labels.some(t=>inside(v.r,cx(t.r),cy(t.r))));
     if(group&&!used.has(group)){record('按钮',name,r,group,scope);continue;}
     const options=ids.filter(v=>v.r[2]>=30&&v.r[3]>=22&&v.r[3]<=100&&
        labels.some(t=>inside(v.r,cx(t.r),cy(t.r))));
     record('按钮',name,r,nearest(r,options,150),scope);
   }
 }
 // Compare consecutive siblings on a common row or column, not overlapping layers.
 const widgets=controls.filter(v=>!['图标','文字'].includes(v.kind));
 for(const a of widgets)for(const axis of [0,1]){
   const gap=b=>b.ref[axis]-a.ref[axis]-a.ref[axis+2];
   const b=widgets.filter(b=>a.parentId!=null&&a.parentId===b.parentId&&a.scope===b.scope&&gap(b)>=0&&gap(b)<=48&&
     (axis?Math.abs(a.ref[0]-b.ref[0])<=1:Math.abs(cy(a.ref)-cy(b.ref))<=1))
     .sort((b,c)=>gap(b)-gap(c))[0];
   if(!b)continue;
   const actual=round(b.actual[axis]-a.actual[axis]-a.actual[axis+2]);
   gaps.push({name:a.name+' → '+b.name,axis:axis?'纵向':'横向',ref:round(gap(b)),actual,delta:round(Math.abs(actual-gap(b)))});
 }
 return {controls,unmatched,gaps};
}
module.exports=geometry;

// The same two colour stops drive the stylesheet, the editor and native decoration.
const defaults = {tone:"#5865f2",finish:"#fa82b1",depth:40,direction:110,opacity:53,fade:false};
const legacy = {violet:"#8b5cf6",emerald:"#10b981",rose:"#f43f5e",amber:"#f59e0b",blurple:"#5865f2"};
const samples = "fc647a ff4265 fd8b49 eeb637 f5e868 a0e65f 36d578 04bfa7 3bdded 48a2ff 5865f2 7253ed 975aec ca63fa e760bd ff9ac9 f4c2b5 f5d8a3 b3dfb2 a0dfe1 99baf5 cbb9fa e9e9ee 9393aa".split(" ");
export function studio({ $, doc, host, api, state }, save) {
  let slot = "tone", queued, last;
  function display(values) {
    const v = {...defaults,...values};
    const a = legacy[v.accent] || v.tone, b = v.fade ? v.finish : a;
    const style = doc.body.style;
    if (!style) return;
    const set = (key,n) => style.setProperty?.("--"+key,String(n));
    doc.body.classList.toggle("economy",!!v.eco);
    $("#language").value = v.lang || "fr";
    $("#tone").value = $("#aCode").value = a;
    $("#finish").value = $("#bCode").value = v.finish;
    $("#fade").checked = v.fade;
    $("#mixBar").style.background = "linear-gradient(to right,"+a+","+b+")";
    for (const id of ["depth","direction","opacity"]) {
      $("#"+id).value = v[id];
      $("#"+id+"Out").textContent = v[id]+(id==="direction"?"°":"%");
    }
    for (const key of ["neon","optMotion","wallpaperPick","wallpaperReset","opacity"]) $("#"+key).disabled = !!v.eco;
    set("photo",v.opacity/100);
    set("accent",a);
    set("accent-2",b);
    const rgb = a.match(/[a-f0-9]{2}/gi).map(x=>parseInt(x,16));
    set("accent-rgb",rgb.join(","));
    const light = rgb.map(x=>x<11 ? x/3294.6 : ((x/255+.055)/1.055)**2.4);
    set("ink",light[0]*.2126+light[1]*.7152+light[2]*.0722>.179?"black":"white");
    for (const [layer,base,weight] of [["bg","#08090e",13],["sidebar","#101016",16],["panel","#14141c",20],["panel-2","#191923",21],["panel-3","#21212d",22],["bg-2","#0e0e17",14]]) {
      const color = x => "color-mix(in srgb,"+base+","+x+" "+v.depth*weight/100+"%)";
      set(layer,color(a));
      set(layer+"-paint","linear-gradient("+v.direction+"deg,"+color(a)+","+color(b)+")");
    }
    const ears = !v.eco && v.ears !== false ? [a,b,!v.reduced_motion] : [];
    const key = JSON.stringify(ears);
    if (key !== last) {
      last = key;
      host.clearTimeout(queued);
      queued = host.setTimeout(()=>api("ears",ears),90);
    }
  }
  function bind() {
    $("#language").onchange = e=>save({lang:e.target.value});
    $("#original").onclick = ()=>save({...defaults,accent:"custom"});
    $("#fade").onchange = e=>save({fade:e.target.checked});
    for (const id of ["depth","direction","opacity","tone","finish"]) {
      const el = $("#"+id);
      const color = id==="tone" || id==="finish";
      const changed = () => color ? {[id]:el.value, ...(id==="finish"?{fade:true}:{accent:"custom"})} : {[id]:Number(el.value)};
      el.oninput = ()=>display({...state.settings,...changed()});
      el.onchange = ()=>save(changed());
      if (color) {
        const hex = $(id==="tone"?"#aCode":"#bCode");
        el.onfocus = hex.onfocus = () => {slot=id;$("#tones").dataset.slot=id;};
        hex.onchange = ()=>{
          const value = hex.value.trim().replace(/^#/,"");
          if (!/^[a-f0-9]{6}$/i.test(value)) return display(state.settings);
          el.value="#"+value;
          el.onchange();
        };
        hex.onkeydown = ev=>{if(ev.key==="Enter") hex.blur();};
      }
    }
    for (const hex of samples) {
      const chip=doc.createElement("button");
      chip.type="button";
      chip.title=chip.style.backgroundColor="#"+hex;
      chip.onclick=()=>{ const el=$("#"+slot); el.value="#"+hex; el.onchange(); };
      $("#tones").appendChild?.(chip);
    }
  }
  return {bind,display};
}

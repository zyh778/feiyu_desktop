/** 在隔离显示中驱动真实 X11 输入，比较窗口实际坐标，避免只测内部状态的假通过。 */
const { app, BrowserWindow, shell, screen, globalShortcut } = require('electron');
const fs = require('node:fs');
const { execFileSync } = require('node:child_process');
const assert = require('node:assert/strict');
// 模拟外部协议成功受理，避免测试因未注册 dsh:// 而走兜底路径掩盖误路由。
const externalRequests = [];
shell.openExternal = async url => { externalRequests.push(url); };
// 驱动器不改变原播放器的资源根目录。
const entry = process.argv.find(value => value.endsWith('/runtime/electron-helper/main.js'));
assert.ok(entry, '缺少播放器入口');
app.commandLine.appendSwitch('password-store', 'basic');
app.setAppPath(require('node:path').dirname(entry));
require(entry);

/** 所有输入严格限制在测试显示，绝不操作用户当前桌面。 */
function mouse(...args) {
  assert.equal(process.env.DAFEIYU_INTERACTION_TEST, '1');
  assert.notEqual(process.env.DISPLAY, ':1');
  return execFileSync('xdotool', args, { timeout: 1500, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();
}
/** 等待实际界面更新。 */
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

app.whenReady().then(async () => {
  let window;
  const results = [];
  let clickMenu;
  fs.writeFileSync(process.env.DAFEIYU_INTERACTION_REPORT + '.progress', '');
  /** 记录每项失败，保证一次运行可覆盖全部交互回归。 */
  async function check(name, run) {
    try { results.push({ name, ok: true, details: await run() }); }
    catch (error) { results.push({ name, ok: false, error: error.message }); }
    fs.appendFileSync(process.env.DAFEIYU_INTERACTION_REPORT + '.progress', JSON.stringify(results.at(-1)) + '\n');
  }
  try {
    for (let index = 0; index < 60; index++) {
      window = BrowserWindow.getAllWindows()[0];
      if (window && !window.isDestroyed()) {
        const ready = await window.webContents.executeJavaScript('typeof sprites !== "undefined" && sprites.length === 1').catch(() => false);
        if (ready) break;
      }
      await sleep(100);
    }
    assert.ok(window, '透明窗口没有创建');
    const evaluate = code => window.webContents.executeJavaScript(code);
    /** 直接读取实际播放器和窗口，使用同一份坐标测量闭环。 */
    const snapshot = async () => ({
      actual: window.getContentBounds(),
      renderer: await evaluate(`(() => { const s=sprites[0]; return {x:s.pos.x,y:s.pos.y,desiredX:Math.round(toScreen(s.pos.x+VIEW.x-s.margin.l)),desiredY:Math.round(toScreen(s.pos.y+VIEW.y-s.margin.t)),active:s.dragState.active,dragging:s.dragState.dragging,velocity:s.throwState?{vx:s.throwState.vx,vy:s.throwState.vy}:null,margin:s.margin,size:s.size,hit:s.hit.getBoundingClientRect().toJSON(),interactive:window.__dshPetDebug.interactive,pointerEvents:getComputedStyle(s.hit).pointerEvents,domTarget:document.elementFromPoint(s.hit.getBoundingClientRect().x+s.hit.getBoundingClientRect().width/2,s.hit.getBoundingClientRect().y+s.hit.getBoundingClientRect().height/2)?.className};})()`),
    });
    /** 固定测试起点，测试期间不让随机漫游干扰输入。 */
    const place = async (x,y) => {
      await evaluate(`(() => {const s=sprites[0];s.stopThrow();s.stopMove();s.stopDragFollow();s.customPos=null;s.pet.fixedEnabled=true;s.sendBounds(${x},${y});})()`);
      await sleep(180);
    };
    /** 把真实鼠标移到宠物命中区中央。 */
    const grasp = async () => {
      const s = await snapshot();
      const point = { x: Math.round(s.actual.x+s.renderer.hit.x+s.renderer.hit.width/2), y:Math.round(s.actual.y+s.renderer.hit.y+s.renderer.hit.height/2) };
      mouse('mousemove', String(point.x), String(point.y));
      await sleep(160);
      mouse('mousedown','1');
      await sleep(40);
      return point;
    };
    /** 真实右键并点击菜单项，覆盖 DOM、preload、IPC 与独立宿主的整条链路。 */
    clickMenu = async label => {
      const data=await snapshot();
      mouse('mousemove',String(Math.round(data.actual.x+data.renderer.hit.x+data.renderer.hit.width/2)),String(Math.round(data.actual.y+data.renderer.hit.y+data.renderer.hit.height/2)));
      await sleep(180);mouse('click','3');
      let item;
      for(let index=0;index<20;index++) {
        item=await evaluate(`(() => {const e=[...document.querySelectorAll('.dsh-pet-menu-item')].find(e=>e.textContent===${JSON.stringify(label)});return e?.getBoundingClientRect().toJSON();})()`);
        if(item)break;
        await sleep(50);
      }
      assert.ok(item,`右键菜单缺少「${label}」`);
      const bounds=window.getContentBounds();
      mouse('mousemove',String(Math.round(bounds.x+item.x+item.width/2)),String(Math.round(bounds.y+item.y+item.height/2)));
      await sleep(80);mouse('click','1');
    };
    /** 从窗口管理器查找真正创建的设置窗口，不能仅依赖 HTTP 200。 */
    const settingsWindows = (visible = false) => {
      try{return mouse('search',...(visible ? ['--onlyvisible'] : []),'--name','^大肥鱼 · 桌宠设置$').split('\n').filter(Boolean);}catch{return [];}
    };
    /** 从窗口管理器查找快捷问答助手窗口（独立进程，ESC 关闭；visible=false 时含已隐藏窗口）。 */
    const assistantWindows = (visible = false) => {
      try{return mouse('search',...(visible ? ['--onlyvisible'] : []),'--name','^大肥鱼 · 快捷问答$').split('\n').filter(Boolean);}catch{return [];}
    };
    await check('四角定位：实际窗口与期望坐标一致', async () => {
      const corners=[];
      for(const corner of ['top-left','top-right','bottom-left','bottom-right']){
        await evaluate(`(() => {const s=sprites[0];s.stopThrow();s.stopMove();s.customPos=null;s.pet.fixedEnabled=true;s.pet.position={corner:'${corner}',marginX:24,marginY:36};s.position();})()`);
        await sleep(220);
        const data=await snapshot();corners.push({corner,...data});
      }
      fs.writeFileSync(process.env.DAFEIYU_INTERACTION_REPORT+'.corners.json',JSON.stringify(corners,null,2));
      for(const item of corners){assert.ok(Math.abs(item.actual.x-item.renderer.desiredX)<=2 && Math.abs(item.actual.y-item.renderer.desiredY)<=2,`${item.corner}：实际 ${item.actual.x},${item.actual.y}；期望 ${item.renderer.desiredX},${item.renderer.desiredY}`);}
      return corners;
    });
    await check('真实拖动：持续跟手且慢放后无跳变', async () => {
      await place(700,420);const before=await snapshot();const point=await grasp();
      for(let index=1;index<=10;index++){mouse('mousemove',String(point.x+index*12),String(point.y-index*4));await sleep(25);}
      await sleep(320);const during=await snapshot();mouse('mouseup','1');await sleep(180);const after=await snapshot();
      const trace={before,during,after};fs.writeFileSync(process.env.DAFEIYU_INTERACTION_REPORT+'.drag.json',JSON.stringify(trace,null,2));
      assert.equal(during.renderer.active,true,'鼠标仍按住时，拖动已提前终止');
      assert.ok(Math.abs(during.actual.x-before.actual.x-120)<=5 && Math.abs(during.actual.y-before.actual.y+40)<=5,`拖动实际增量 ${during.actual.x-before.actual.x},${during.actual.y-before.actual.y}`);
      assert.ok(Math.hypot(after.actual.x-during.actual.x,after.actual.y-during.actual.y)<=3,'慢放后发生位移或跳变');
      return trace;
    });
    await check('甩抛回弹：初速方向正确、碰右边缘后反向、画面与物理位置一致', async () => {
      await place(900,280);const point=await grasp();
      for(let index=1;index<=6;index++){mouse('mousemove',String(point.x+index*65),String(point.y));await sleep(16);}
      mouse('mouseup','1');
      // X11 的松手事件异步抵达；先确认真正进入飞行，不能把拖动尾帧当成零速飞行。
      let released=false;
      for(let i=0;i<40;i++){
        const current=await snapshot();
        if(!current.renderer.active && current.renderer.velocity){released=true;break;}
        await sleep(10);
      }
      assert.ok(released,'松手后未进入飞行状态');
      const samples=[];
      for(let index=0;index<40;index++){samples.push(await snapshot());await sleep(30);}
      fs.writeFileSync(process.env.DAFEIYU_INTERACTION_REPORT+'.throw.json',JSON.stringify(samples,null,2));
      assert.ok(samples.some(s=>s.renderer.velocity?.vx>100),'甩出后没有向右初速度');
      assert.ok(samples.some(s=>s.renderer.velocity?.vx< -50),'碰到右边缘后没有反弹');
      // 主进程和 renderer 的快照跨进程异步，允许最多两帧速度对应的采样差；
      // 老问题会在边界长期偏离 100~250px，并非正常的一帧时间差。
      assert.ok(samples.every(s=>Math.abs(s.actual.x-s.renderer.desiredX)<=5+Math.abs(s.renderer.velocity?.vx||0)*0.034 &&
        Math.abs(s.actual.y-s.renderer.desiredY)<=5+Math.abs(s.renderer.velocity?.vy||0)*0.034),'飞行中出现超过两帧运动量的窗口偏移');
      await evaluate('sprites[0].stopThrow();true'); await sleep(100);
      const stable=await snapshot();
      assert.ok(Math.abs(stable.actual.x-stable.renderer.desiredX)<=2 && Math.abs(stable.actual.y-stable.renderer.desiredY)<=2,'飞行暂停后窗口与物理位置未对齐');
      return samples;
    });
    await check('跨屏：经过屏幕接缝时身体保持完整', async () => {
      await evaluate(`applyDeskGeometry({hull:{x:0,y:0,width:1920,height:1080},areas:[{x:0,y:0,width:960,height:1080},{x:960,y:0,width:960,height:1080}],primaryIndex:0});sprites[0].space=null;`);
      try {
        await place(797,420);
        const data=await snapshot();
        assert.ok(data.renderer.hit.left>=-1 && data.renderer.hit.right<=data.actual.width+1,'跨屏时身体被画布边界裁剪');
        return data;
      } finally {
        await evaluate(`applyDeskGeometry({hull:{x:0,y:0,width:1920,height:1080},areas:[{x:0,y:0,width:1920,height:1080}],primaryIndex:0});sprites[0].space=null;`);
      }
    });
    await check('对话：修复穿透后文本框仍能点击和键盘输入', async () => {
      await place(700,420);
      await evaluate('sprites[0].showChatFromMenu();true');
      await sleep(400);
      const input=await evaluate(`(() => {const e=document.querySelector('.dsh-pet-chat textarea');return e?e.getBoundingClientRect().toJSON():null;})()`);
      assert.ok(input,'对话输入框未创建');
      const b=window.getContentBounds();
      mouse('mousemove',String(Math.round(b.x+input.x+input.width/2)),String(Math.round(b.y+input.y+input.height/2)));
      await sleep(180);mouse('click','1');mouse('type','--clearmodifiers','hello');await sleep(120);
      const value=await evaluate(`document.querySelector('.dsh-pet-chat textarea').value`);
      assert.equal(value,'hello');
      await evaluate('sprites[0].chatClose();true');
      return {inputAccepted:true};
    });
    await check('右键菜单：桌宠设置打开独立窗口，不调用 DSH 协议', async () => {
      await place(700,420);
      await clickMenu('桌宠设置');
      for(let index=0;index<40 && settingsWindows().length===0;index++)await sleep(100);
      const ids=settingsWindows();
      assert.equal(ids.length,1,`点击桌宠设置后没有独立窗口；外部协议请求：${JSON.stringify(externalRequests)}`);
      assert.deepEqual(externalRequests,[],'独立桌宠误调用了外部 DSH 协议');
      return {windowId:ids[0]};
    });
    await check('右键菜单：设置隐藏到托盘后再次点击可恢复并聚焦原设置窗口', async () => {
      // 独立验证恢复行为；即使首次菜单误路由，也能复现宿主对已有进程的处理。
      const endpoint=new URL('/desktop/open-settings',process.env.DSH_PET_SITE_URL);
      assert.equal((await fetch(endpoint,{method:'POST'})).status,200);
      for(let index=0;index<40 && settingsWindows().length===0;index++)await sleep(100);
      const ids=settingsWindows();assert.equal(ids.length,1,'设置窗口未创建');
      // 等窗口首次映射完成，再用窗口管理器关闭热键验证“隐藏到托盘”路径。
      for(let index=0;index<30 && mouse('getactivewindow')!==ids[0];index++)await sleep(100);
      mouse('windowactivate',ids[0]);mouse('key','--clearmodifiers','alt+F4');
      for(let index=0;index<30 && settingsWindows(true).length;index++)await sleep(100);
      assert.equal(settingsWindows(true).length,0,'关闭设置后没有隐藏到托盘');
      await clickMenu('桌宠设置');
      for(let index=0;index<30;index++) {
        if(mouse('getactivewindow')===ids[0])break;
        await sleep(100);
      }
      assert.equal(mouse('getactivewindow'),ids[0],'再次点击后原设置窗口未回到前台');
      assert.deepEqual(settingsWindows(),ids,'再次打开产生了重复窗口');
      return {windowId:ids[0],focused:true};
    });
    await check('右键菜单：关闭设置后可以重新打开且只有一个窗口', async () => {
      const ids=settingsWindows();assert.equal(ids.length,1,'设置窗口不存在');
      // 通过窗口管理器正常关闭，覆盖设置子进程退出后的重新创建。
      mouse('windowactivate',ids[0]);mouse('key','--clearmodifiers','alt+F4');
      for(let index=0;index<30 && settingsWindows(true).length;index++)await sleep(100);
      assert.equal(settingsWindows(true).length,0,'设置窗口没有关闭');
      await clickMenu('桌宠设置');
      for(let index=0;index<40 && settingsWindows().length===0;index++)await sleep(100);
      assert.equal(settingsWindows().length,1,'关闭后未能重新打开唯一设置窗口');
      return {reopened:true};
    });
    await check('右键菜单：快捷问答在鼠标所在屏幕居中，失焦隐藏，再唤起，ESC 关闭', async () => {
      await place(700,420);
      await clickMenu('快捷问答');
      for(let index=0;index<40 && assistantWindows(true).length===0;index++)await sleep(100);
      const ids=assistantWindows(true);
      assert.equal(ids.length,1,'点击快捷问答后没有独立助手窗口');
      // 鼠标只选择显示器；窗口应居中于工作区而非菜单点击位置。
      const geo=mouse('getwindowgeometry','--shell',ids[0]);
      const g={};for(const line of geo.split('\n')){const m=line.match(/^(\w+)=(.+)$/);if(m)g[m[1]]=Number(m[2]);}
      const located=String(mouse('getmouselocation')).match(/x:(\d+)\s+y:(\d+)/);
      assert.ok(located,'无法读取鼠标位置');
      const cursor={x:Number(located[1]),y:Number(located[2])};
      const area=screen.getDisplayNearestPoint(cursor).workArea;
      assert.ok(Math.abs(g.X+g.WIDTH/2-area.x-area.width/2)<=2,'助手窗口没有水平居中');
      assert.ok(Math.abs(g.Y+g.HEIGHT/2-area.y-area.height/2)<=2,'助手窗口没有垂直居中');
      assert.ok(g.HEIGHT<=Math.floor(area.height/2),'助手窗口超过半屏高度');
      // 未固定（默认）：先把焦点交给助手（拿过焦点才有失焦可谈），再逐个激活宠物进程的窗口
      // （同一进程挂多个 X 窗口，未必第一个就是可取得焦点的 BrowserWindow）→ 任一取得焦点即应隐藏。
      // 宠物窗口按 _NET_WM_PID 找：按名字 '^大肥鱼$' 会误中助手（其 WM_NAME 也是应用名「大肥鱼」）。
      mouse('windowactivate',ids[0]);
      let activeId='';
      for(let index=0;index<30 && (activeId=String(mouse('getactivewindow')).trim())!==ids[0];index++)await sleep(100);
      let petIds=[];
      try{petIds=mouse('search','--pid',String(process.pid)).split('\n').filter(Boolean);}catch{}
      if(!petIds.length){try{petIds=mouse('search','--name','^大肥鱼$').split('\n').filter(id=>!ids.includes(id));}catch{}}
      let hiddenNow=false;
      for(const petId of petIds){
        mouse('windowactivate',petId);
        for(let index=0;index<10 && !hiddenNow;index++){await sleep(100);hiddenNow=assistantWindows(true).length===0;}
        if(hiddenNow)break;
      }
      if(!hiddenNow){mouse('mousemove','150','300');mouse('click','1');
        for(let index=0;index<30 && !hiddenNow;index++){await sleep(100);hiddenNow=assistantWindows(true).length===0;}}
      if(!hiddenNow)throw new Error(`未固定时失焦没有自动隐藏；active=${activeId}/${String(mouse('getactivewindow')).trim()} pet=${JSON.stringify(petIds)}`);
      assert.ok(assistantWindows(false).length===1,'失焦隐藏后助手进程窗口不应被销毁');
      // 再次从菜单唤起：复用隐藏的进程，在鼠标所在屏幕重新居中。
      await clickMenu('快捷问答');
      for(let index=0;index<40 && assistantWindows(true).length===0;index++)await sleep(100);
      assert.equal(assistantWindows(true).length,1,'隐藏后再次点击未能重新显示');
      // ESC 关闭：助手窗口进程拦截 Escape 后整窗退出
      const last=assistantWindows(true)[0];
      mouse('windowactivate',last);
      for(let index=0;index<30 && mouse('getactivewindow')!==last;index++)await sleep(100);
      mouse('key','--clearmodifiers','Escape');
      for(let index=0;index<30 && assistantWindows().length;index++)await sleep(100);
      assert.equal(assistantWindows().length,0,'按 ESC 后助手窗口没有关闭');
      return {centered:true,autoHide:true,reusable:true};
    });
    /** 快捷键测试请求经过真实宿主、私有控制通道和 Electron 全局注册。 */
    const shortcutSettings = async value => {
      const response=await fetch(new URL('/desktop/app-settings',process.env.DSH_PET_SITE_URL),value===undefined?{}:{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({assistantShortcut:value})});
      return {status:response.status,data:await response.json()};
    };
    /** 确认由键盘实际唤起窗口，不能只断言接口返回成功。 */
    const wakeWithShortcut = async shortcut => {
      mouse('key','--clearmodifiers',shortcut);
      for(let index=0;index<50&&assistantWindows(true).length===0;index++)await sleep(100);
      const ids=assistantWindows(true);assert.equal(ids.length,1,'全局快捷键未唤起助手');
      for(let index=0;index<30&&mouse('getactivewindow')!==ids[0];index++)await sleep(100);
      assert.equal(mouse('getactivewindow'),ids[0],'助手没有获得键盘焦点');
      return ids[0];
    };
    /** 关闭助手后等待子进程退出，下一次按键覆盖首次创建路径。 */
    const closeAssistant = async () => {
      const ids=assistantWindows(true);
      if(ids.length){mouse('windowactivate',ids[0]);mouse('key','--clearmodifiers','Escape');}
      for(let index=0;index<40&&assistantWindows().length;index++)await sleep(100);
      assert.equal(assistantWindows().length,0);await sleep(150);
    };
    await check('全局快捷键：桌宠隐藏且其他窗口聚焦时仍可唤起并复用助手',async()=>{
      let current;
      for(let index=0;index<50;index++){current=await shortcutSettings();if(current.data.shortcutStatus?.registered)break;await sleep(100);}
      assert.equal(current.data.assistantShortcut,'Control+Alt+Space');
      assert.equal(current.data.shortcutStatus?.registered,true,'默认快捷键未注册');
      window.hide();
      try{
        const settings=settingsWindows(true);if(settings.length)mouse('windowactivate',settings[0]);
        const first=await wakeWithShortcut('ctrl+alt+space');
        assert.equal(await wakeWithShortcut('ctrl+alt+space'),first,'重复按键创建了重复窗口');
        if(settings.length){mouse('windowactivate',settings[0]);for(let index=0;index<30&&assistantWindows(true).length;index++)await sleep(100);}
        assert.equal(await wakeWithShortcut('ctrl+alt+space'),first,'隐藏后没有复用原窗口');
        await closeAssistant();
        return {focused:true,reused:true};
      }finally{window.showInactive();}
    });
    await check('全局快捷键：修改立即生效并持久化，旧键释放',async()=>{
      const result=await shortcutSettings('Ctrl+Alt+Q');
      assert.equal(result.status,200);assert.equal(result.data.shortcutStatus.activeShortcut,'Control+Alt+Q');
      const saved=JSON.parse(fs.readFileSync(require('node:path').join(process.env.DAFEIYU_DATA_DIR,'preferences.json'),'utf8'));
      assert.equal(saved.assistantShortcut,'Control+Alt+Q');
      mouse('key','--clearmodifiers','ctrl+alt+space');await sleep(250);
      assert.equal(assistantWindows().length,0,'旧快捷键没有释放');
      await wakeWithShortcut('ctrl+alt+q');await closeAssistant();
      return {saved:true};
    });
    await check('全局快捷键：冲突不覆盖旧配置，旧快捷键仍可使用',async()=>{
      assert.ok(globalShortcut.register('Control+Alt+J',()=>{}),'无法设置测试占用键');
      try{
        const result=await shortcutSettings('Ctrl+Alt+J');assert.equal(result.status,409);assert.match(result.data.error,/占用|支持/);
        const current=await shortcutSettings();assert.equal(current.data.assistantShortcut,'Control+Alt+Q');
        assert.equal(current.data.shortcutStatus.activeShortcut,'Control+Alt+Q');
        await wakeWithShortcut('ctrl+alt+q');await closeAssistant();
        return {oldShortcutRetained:true};
      }finally{globalShortcut.unregister('Control+Alt+J');}
    });
    await check('全局快捷键：留空禁用后不再响应，可重新启用',async()=>{
      const disabled=await shortcutSettings('');assert.equal(disabled.status,200);assert.equal(disabled.data.shortcutStatus.registered,false);
      mouse('key','--clearmodifiers','ctrl+alt+q');await sleep(250);assert.equal(assistantWindows().length,0);
      const enabled=await shortcutSettings('Ctrl+Alt+Space');assert.equal(enabled.data.shortcutStatus.registered,true);
      await wakeWithShortcut('ctrl+alt+space');await closeAssistant();return {disabled:true,reenabled:true};
    });
  } catch(error) { results.push({name:'测试启动',ok:false,error:error.stack}); }
  finally { try{mouse('mouseup','1');}catch{} }
  fs.writeFileSync(process.env.DAFEIYU_INTERACTION_REPORT,JSON.stringify({results,passed:results.length===13&&results.every(r=>r.ok)},null,2));
  // 退出会销毁当前驱动进程，成功与否交给外部 runner 检查。
  if(clickMenu)await clickMenu('退出大肥鱼');
});

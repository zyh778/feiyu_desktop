/** 守住真实窗口布局与身体命中区的坐标契约。 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { fitDesktopCanvas } from '../src/shared/displays.ts';
const require=createRequire(import.meta.url);
const { pointerZone, decideWindowIgnore }=require('../runtime/electron-helper/pointer-target.js');

for(const [corner,x,y,wx,wy] of [
  ['左上',24,36,0,0],['右上',1590,36,1308,0],
  ['左下',24,872,0,588],['右下',1590,872,1308,588],
]) {
  test(`${corner}：外框留在工作区内，宠物位置不被边界夹取改变`,()=>{
    const result=fitDesktopCanvas({x,y,width:306,height:186,padding:153,area:{x:0,y:0,width:1920,height:1080}});
    assert.deepEqual(result.window,{x:wx,y:wy,width:612,height:492});
    assert.equal(result.window.x+result.margin.l,x);
    assert.equal(result.window.y+result.margin.t,y);
    assert.equal(306+result.margin.l+result.margin.r,result.window.width);
    assert.equal(186+result.margin.t+result.margin.b,result.window.height);
  });
}

test('副屏、负原点和任务栏偏移遵循同一坐标契约',()=>{
  for(const area of [{x:1920,y:27,width:1920,height:1053},{x:-1920,y:-100,width:1920,height:1080}]) {
    const result=fitDesktopCanvas({x:area.x+24,y:area.y+36,width:306,height:186,padding:153,area});
    assert.equal(result.window.x,area.x);
    assert.equal(result.window.y,area.y);
    assert.equal(result.window.x+result.margin.l,area.x+24);
    assert.equal(result.window.y+result.margin.t,area.y+36);
  }
});

test('画布大于屏幕时缩减透明留白，不向窗口管理器请求超大外框',()=>{
  const result=fitDesktopCanvas({x:20,y:30,width:700,height:420,padding:350,area:{x:0,y:0,width:1280,height:720}});
  assert.deepEqual(result.window,{x:0,y:0,width:1280,height:720});
  assert.equal(result.margin.l,20);assert.equal(result.margin.t,30);
});

test('异常几何不能产生 NaN 或非法原生窗口请求',()=>{
  const valid={x:24,y:36,width:306,height:186,padding:153,area:{x:0,y:0,width:1920,height:1080}};
  for(const invalid of [{...valid,x:NaN},{...valid,width:0},{...valid,padding:-1},{...valid,area:{...valid.area,height:0}}]) {
    assert.throws(()=>fitDesktopCanvas(invalid),RangeError);
  }
});

test('靠边偏移后的身体仍可点击，原窗口中心的透明位置继续穿透',()=>{
  const bounds={x:1308,y:0,width:612,height:492};
  const input={dragging:false,rects:[],body:{x:377.625,y:74.25,width:114.75,height:136.265625}};
  const bodyPoint={x:1740,y:140};
  const transparentPoint={x:1600,y:270};
  assert.equal(pointerZone(bounds,bodyPoint,input),'body');
  assert.equal(pointerZone(bounds,transparentPoint,input),'margin');
  assert.equal(decideWindowIgnore(bounds,bodyPoint,true,false,0,input),false);
  assert.equal(decideWindowIgnore(bounds,transparentPoint,false,false,500,input),true);
});

test('拖动期间移出身体和窗口，仍保留输入租约',()=>{
  assert.equal(decideWindowIgnore({x:0,y:0,width:612,height:492},{x:1800,y:900},true,true,500,{dragging:true,rects:[],body:{x:24,y:36,width:100,height:140}}),false);
});

test('Linux 主进程改变穿透后，鼠标回到身体时必须重新取得输入', async()=>{
  const fs=await import('node:fs/promises');
  const vm=await import('node:vm');
  let nativeIgnoring=true;
  const context={CONFIG:{platform:'linux'},window:{__dshPetDebug:{},petBridge:{setInteractive:flag=>{nativeIgnoring=!flag;}}}};
  const source=await fs.readFile(new URL('../runtime/electron-helper/sprite.js',import.meta.url),'utf8');
  vm.runInNewContext(source+'\nthis.TestSprite=PetSprite;',context);
  // 渲染器记得“可交互”，但主进程已因光标移出而改成穿透，模拟两个调用方。
  context.TestSprite.prototype.setInteractive.call({_interactive:true},true);
  assert.equal(nativeIgnoring,false);
});

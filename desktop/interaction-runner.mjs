/** 在 npm 的 Xvfb + D-Bus 隔离会话中运行真实 Mutter/X11 交互回归。 */
import { spawn, execFileSync } from 'node:child_process';
import fs from 'node:fs/promises';
import path from 'node:path';
import os from 'node:os';

const root=process.cwd();
const scratch=await fs.mkdtemp(path.join(os.tmpdir(),'dafeiyu-interaction-'));
const output=path.join(root,'desktop/interaction-result.json');
const log=await fs.open(path.join(scratch,'runtime.log'),'w');
const binary=path.join(root,'runtime/electron/electron');
let wm,child;
/** 对生成的测试启动脚本进行 POSIX 引号转义，支持项目路径中的空格。 */
const quote=value=>"'"+value.replaceAll("'","'\\''")+"'";
try {
  if(!process.env.DISPLAY || process.env.DISPLAY===':1')throw new Error('请通过 npm run test:interaction 启动隔离显示');
  const data=path.join(scratch,'data');
  const wrapper=path.join(scratch,'electron-wrapper');
  // 仅给透明宠物注入测试驱动；设置窗口使用真实入口启动。
  await fs.writeFile(wrapper,`#!/bin/sh\ncase "$1" in\n  */runtime/electron-helper/main.js) exec ${quote(binary)} ${quote(path.join(root,'desktop/interaction-regression.cjs'))} "$@" ;;\n  *) exec ${quote(binary)} "$@" --password-store=basic 2>${quote(path.join(scratch,'settings.log'))} ;;\nesac\n`,{mode:0o755});
  // 首次配置由真实程序生成，测试关闭自动碎碎念，避免不相关网络调用。
  execFileSync(path.join(root,'dafeiyu'),['--check'],{env:{...process.env,DAFEIYU_DATA_DIR:data,DAFEIYU_AUTOWHISPER:'0'},stdio:'pipe'});
  const configPath=path.join(data,'dsh-pet/main-config.jsonc');
  const config=JSON.parse(await fs.readFile(configPath,'utf8'));
  config.pets[0]={...config.pets[0],size:306,fixedEnabled:true,whisperEnabled:false,workStatusEnabled:false};
  await fs.writeFile(configPath,JSON.stringify(config));
  wm=spawn('mutter',['--x11','--replace','--sm-disable'],{stdio:['ignore',log.fd,log.fd],env:{...process.env,LIBGL_ALWAYS_SOFTWARE:'1'}});
  let ready=false;
  for(let index=0;index<60;index++) {
    try { if(execFileSync('xprop',['-root','_NET_SUPPORTING_WM_CHECK'],{encoding:'utf8',timeout:1000}).includes('window id')){ready=true;break;} }catch{}
    await new Promise(resolve=>setTimeout(resolve,100));
  }
  if(!ready)throw new Error('Mutter 未启动，请查看 '+scratch+'/runtime.log');
  const env={...process.env,ELECTRON_RUN_AS_NODE:'1',DAFEIYU_DATA_DIR:data,DSH_PET_ELECTRON_PATH:wrapper,DAFEIYU_INTERACTION_TEST:'1',DAFEIYU_INTERACTION_REPORT:output,XDG_CONFIG_HOME:path.join(scratch,'profile')};
  for(const key of ['DSH_PET_SMOKE','DAFEIYU_SETTINGS_CAPTURE','DAFEIYU_CAPTURE_ONLY','DAFEIYU_HEADLESS'])delete env[key];
  child=spawn(binary,[path.join(root,'lib/desktop.js')],{env,stdio:['ignore',log.fd,log.fd]});
  await fs.rm(output,{force:true});
  let result;
  for(let index=0;index<450;index++) {
    try { result=JSON.parse(await fs.readFile(output,'utf8'));break; }catch{}
    await new Promise(resolve=>setTimeout(resolve,100));
  }
  if(!result)throw new Error('交互测试超时，请查看 '+scratch+'/runtime.log');
  // 菜单退出会结束驱动所在的宠物进程，由宿主侧确认后台也已正常退出。
  for(let index=0;index<40 && child.exitCode===null;index++)await new Promise(resolve=>setTimeout(resolve,100));
  const stopped=child.exitCode===0;
  result.results.push({name:'右键菜单：退出大肥鱼会关闭独立后台',ok:stopped,...(stopped?{}:{error:'点击退出后后台仍在运行'})});
  result.passed=result.passed&&stopped;
  await fs.writeFile(output,JSON.stringify(result,null,2));
  console.log(JSON.stringify(result.results.map(({name,ok,error})=>({name,ok,error})),null,2));
  process.exitCode=result.passed?0:1;
} finally {
  child?.kill('SIGTERM'); wm?.kill('SIGTERM'); await log.close();
}

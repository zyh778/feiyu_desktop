/** 在真实设置页面验证新增滑块、尺寸比例和休息控制。 */
const assert = require('node:assert/strict');

/** 通过页面控件和宿主 API 双重检查保存结果。 */
module.exports = async function checkSettingsFeatures(window) {
  const evaluate = source => window.webContents.executeJavaScript(source);
  /** 等待配置保存或界面状态回填，避免固定延时掩盖异步错误。 */
  async function until(source, message) {
    const deadline = Date.now() + 5000;
    while (Date.now() < deadline) {
      if (await evaluate(source)) return;
      await new Promise(resolve => setTimeout(resolve, 40));
    }
    throw new Error(message);
  }
  await until('typeof draftWeights==="object" && !element("sleep-pet").disabled', '新增配置控件未初始化');
  await evaluate('element("weight-idle").value=99;element("weight-idle").dispatchEvent(new Event("input"));true');
  assert.equal(await evaluate('draftWeights.idle+draftWeights.turn+draftWeights.move'), 100);
  await evaluate('element("weight-idle").value=40;element("weight-idle").dispatchEvent(new Event("input"));element("size-percent").value=9;element("save").click();true');
  await until('!element("save").disabled && config.pets[0].sizePercent===9', '占屏比例和动作频率未保存');
  const saved = await evaluate('fetch("/dsh-pet-7340/config").then(response=>response.json()).then(value=>({percent:value.main.pets[0].sizePercent,weights:value.main.animationWeights}))');
  assert.equal(saved.percent, 9);
  assert.deepEqual(saved.weights, { idle: 40, turn: 5, move: 5 });
  await evaluate('element("size-percent").value=0;element("save").click();true');
  await until('element("notice").textContent.includes("人物占屏比例")', '非法比例未拦截');
  assert.equal(await evaluate('config.pets[0].sizePercent'), 9);
  await evaluate('element("size-percent").value=9;element("sleep-pet").click();true');
  await until('petSleeping && element("sleep-pet").textContent==="唤醒桌宠"', '设置页休息控制未生效');
  assert.equal(await evaluate('element("say").disabled'), true);
  await evaluate('element("sleep-pet").click();true');
  await until('!petSleeping && !element("say").disabled', '设置页唤醒控制未生效');
  return ['动作频率滑块限制百分比并正确保存', '人物占屏比例保存和异常输入校验正常', '休息和唤醒按钮同步后台状态'];
};

/** 在隔离桌宠窗口中验证从上游迁入的休息、比例和菜单交互。 */
const assert = require('node:assert/strict');

/** 调用正式渲染入口和真实本机接口，不用用户数据或外部模型。 */
module.exports = async function checkPetFeatures(window) {
  const evaluate = source => window.webContents.executeJavaScript(source);
  /** 等待异步视频切换或状态轮询完成，超时后明确失败。 */
  async function until(source, message) {
    const deadline = Date.now() + 5000;
    while (Date.now() < deadline) {
      if (await evaluate(source)) return;
      await new Promise(resolve => setTimeout(resolve, 40));
    }
    throw new Error(message);
  }
  assert.equal(await evaluate('document.getElementById("root").getBoundingClientRect().top'), 0);
  await evaluate('sprites[0].requestSleep(true).then(()=>true)');
  await until('sprites[0].sleeping && sprites[0].anim==="原地小憩沉眠" && (sprites[0].front===0?sprites[0].videoA:sprites[0].videoB).loop', '睡眠没有切到循环休息动画');
  await evaluate('sprites[0].playIdle();sprites[0].playOnce("涮火锅");true');
  assert.equal(await evaluate('sprites[0].anim'), '原地小憩沉眠');
  assert.equal(await evaluate('sprites[0].moveRef===null && sprites[0].throwRef===null'), true);
  await evaluate('sprites[0].onClick();true');
  await until('!sprites[0].sleeping', '点击没有唤醒桌宠');
  const size = await evaluate(`(() => {
    const sprite=sprites[0], saved=sprite.pet.sizePercent;
    sprite.pet.sizePercent=1;sprite.relayout();
    const actual=sprite.size, expected=S.resolvePetSizePx(sprite.pet.size,1,PRIMARY_AREA.width);
    sprite.pet.sizePercent=saved;sprite.relayout();
    return {actual,expected,restored:sprite.size};
  })()`);
  assert.ok(Math.abs(size.actual - size.expected) < .001);
  assert.ok(size.restored > size.actual);
  const menu = await evaluate(`(() => {
    const mounted=S.mountContextMenu({tree:[{label:'分支',children:[{label:'子项',action:'child'}]},{label:'叶子',action:'leaf'}],x:10,y:10,onAction:()=>{}});
    const columns=mounted.el.querySelectorAll('.dsh-pet-menu-column');
    columns[0].children[0].dispatchEvent(new MouseEvent('mouseenter'));
    const opened=columns[1].style.display==='block';
    columns[0].children[1].dispatchEvent(new MouseEvent('mouseenter'));
    const closed=columns[1].style.display==='none';mounted.close();return {opened,closed};
  })()`);
  assert.deepEqual(menu, { opened: true, closed: true });
  return ['休息使用原有动画循环，随机动作不能打断，点击可唤醒', '占屏比例同步改变画框与命中区域', '画布原点正确，叶子菜单会收起子菜单'];
};

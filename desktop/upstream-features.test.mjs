/** 上游小功能的兼容验证：旧配置、异常输入、尺寸与睡眠状态变化。 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { actionPercent, parseWeights, withWeight } from '../src/shared/weights.ts';
import { resolvePetSizePx } from '../src/shared/pet-size.ts';
import { SleepStore } from '../src/host/sleep.ts';
import { saveUserConfig } from '../src/host/config.ts';

const pet = { id: 'test', name: '测试', size: 462, balanceEnabled: false, whisperEnabled: true,
  display: 'desktop', position: { corner: 'bottom-right', marginX: 24, marginY: 36 } };

test('人物占屏比例按本体换算，保留旧像素上限并兼容小屏', () => {
  assert.equal(resolvePetSizePx(462, undefined, 1920), 462);
  assert.equal(resolvePetSizePx(900, 10, 1280), 128 / 0.375);
  assert.equal(resolvePetSizePx(900, 20, 640), 128 / 0.375);
  assert.equal(resolvePetSizePx(462, 150, 1920), 462);
  for (const invalid of [NaN, -1, 0, Infinity, '10']) assert.equal(resolvePetSizePx(462, invalid, 1280), 462);
});

test('动作频率调整只改变当前项，随机动作占比永不为负', () => {
  const weights = { idle: 10, turn: 5, move: 5 };
  assert.equal(actionPercent(weights), 80);
  assert.deepEqual(withWeight(weights, 'idle', 99), { idle: 90, turn: 5, move: 5 });
  assert.deepEqual(weights, { idle: 10, turn: 5, move: 5 });
  for (const value of [-10, NaN, Infinity]) assert.equal(withWeight(weights, 'move', value).move, 0);
  for (const invalid of [null, [], {}, { idle: -1, turn: 1, move: 1 }, { idle: 90, turn: 20, move: 5 }]) {
    assert.equal(parseWeights(invalid), undefined);
  }
});

test('新偏好保存后保留百分比和权重，拒绝异常输入', () => {
  const config = { pets: [{ ...pet, sizePercent: 12 }], animationWeights: { idle: 20, turn: 10, move: 5 } };
  const result = saveUserConfig(config);
  assert.equal(result.pets[0].sizePercent, 12);
  assert.deepEqual(result.animationWeights, config.animationWeights);
  for (const invalid of [0, -1, NaN, Infinity, '20']) {
    assert.equal(saveUserConfig({ ...config, pets: [{ ...pet, sizePercent: invalid }] }), null);
  }
  assert.equal(saveUserConfig({ ...config, animationWeights: { idle: 90, turn: 20, move: 0 } }), null);
  assert.ok(saveUserConfig({ pets: [pet] }));
});

test('睡眠状态按宠物隔离且幂等，唤醒或重新启动后恢复正常', () => {
  const writes = [];
  const store = new SleepStore((id, state) => writes.push({ id, state }));
  assert.equal(store.enter('a', '原地小憩沉眠'), true);
  assert.equal(store.enter('a', '待机呼吸休闲'), false);
  assert.equal(store.sleeping('a'), true);
  assert.equal(store.sleeping('b'), false);
  assert.equal(writes.length, 1);
  assert.equal(store.wake('a'), true);
  assert.equal(store.wake('a'), false);
  assert.deepEqual(writes.at(-1), { id: 'a', state: { sleeping: false } });
  assert.equal(new SleepStore(() => {}).sleeping('a'), false);
});

test('上游拖拽跟手开关默认开启并验证异常值', () => {
  const config = { pets: [{ ...pet }], physics: { gravity: 1400, restitution: 0.78, groundFriction: 2.5, ceilingBounce: true, throwPower: 1, petCollision: false, dragSpring: false } };
  assert.equal(saveUserConfig(config).physics.dragSpring, false);
  assert.equal(saveUserConfig({ ...config, physics: { ...config.physics, dragSpring: 'false' } }), null);
  assert.equal(saveUserConfig({ ...config, physics: { ...config.physics, dragSpring: undefined } }).physics.dragSpring, undefined);
});

test('桌面 Helper 具备上游气泡交互和余额窄屏排版钩子', async () => {
  const sprite = await readFile(new URL('../runtime/electron-helper/sprite.js', import.meta.url), 'utf8');
  const css = await readFile(new URL('../runtime/electron-helper/index.html', import.meta.url), 'utf8');
  assert.match(sprite, /dragSpring !== false/);
  assert.match(sprite, /onBubbleClick/);
  assert.match(sprite, /pet-bub-tier-line/);
  assert.match(css, /\.pet-bubble\.is-popping/);
});

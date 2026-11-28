/** 快捷助手几何规则：负坐标多屏、小屏、最小尺寸与边缘夹取。 */
import test from 'node:test';
import assert from 'node:assert/strict';
import geometry from './assistant-geometry.cjs';
const { DEFAULT_WIDTH, DEFAULT_HEIGHT, centerInWorkArea, heightLimit, resizeBounds } = geometry;
const area = { x: 0, y: 24, width: 1280, height: 776 };

test('窗口在选中屏幕的工作区中心打开，不再使用屏内鼠标坐标', () => {
  assert.equal(DEFAULT_WIDTH, 600);
  assert.equal(DEFAULT_HEIGHT, 280);
  assert.equal(typeof centerInWorkArea, 'function');
  assert.deepEqual(centerInWorkArea({ width: 600, height: 280 }, area), { x: 340, y: 272, width: 600, height: 280 });
  assert.equal(heightLimit(area), 388);
});

test('负坐标副屏及小屏唤起都保持完整可见', () => {
  for (const display of [area, { x: -1920, y: -400, width: 1920, height: 1080 }, { x: 0, y: 0, width: 400, height: 230 }]) {
    const bounds = centerInWorkArea({ width: 950, height: 700 }, display);
    assert.ok(bounds.x >= display.x && bounds.y >= display.y);
    assert.ok(bounds.x + bounds.width <= display.x + display.width);
    assert.ok(bounds.height <= Math.floor(display.height / 2));
    assert.ok(Math.abs(bounds.x + bounds.width / 2 - display.x - display.width / 2) <= .5);
    assert.ok(Math.abs(bounds.y + bounds.height / 2 - display.y - display.height / 2) <= .5);
  }
});

test('八个缩放方向均保留相对锚点、最小尺寸和屏幕边距', () => {
  const original = { x: 300, y: 200, width: 600, height: 300 };
  for (const direction of ['n', 's', 'e', 'w', 'ne', 'nw', 'se', 'sw']) {
    for (const delta of [-2000, -40, 0, 40, 2000]) {
      const bounds = resizeBounds(original, direction, delta, delta, area);
      assert.ok(bounds.width >= 440 && bounds.height >= 240);
      assert.ok(bounds.height <= Math.floor(area.height / 2), '手动缩放不能超过半屏');
      assert.ok(bounds.x >= 8 && bounds.y >= 32);
      assert.ok(bounds.x + bounds.width <= 1272 && bounds.y + bounds.height <= 792);
      if (!direction.includes('w')) assert.equal(bounds.x, original.x);
      if (!direction.includes('n')) assert.equal(bounds.y, original.y);
      if (!direction.includes('e')) assert.equal(bounds.x + bounds.width, original.x + original.width);
      if (!direction.includes('s')) assert.equal(bounds.y + bounds.height, original.y + original.height);
    }
  }
});

test('缩放拒绝非有限坐标和非法方向，触边后按原始矩形计算', () => {
  const original = { x: 300, y: 200, width: 600, height: 420 };
  for (const invalid of [NaN, Infinity, -Infinity, '20', null]) assert.deepEqual(resizeBounds(original, 'se', invalid, 1, area), original);
  assert.deepEqual(resizeBounds(original, 'invalid', 50, 50, area), original);
  assert.equal(resizeBounds(original, 'se', 2000, 2000, area).width, 972);
  assert.equal(resizeBounds(original, 'se', 30, 10, area).width, 630);
});

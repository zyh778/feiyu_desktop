/** 快捷问答的默认窗口尺寸；用户未缩放时始终使用这组尺寸。 */
const DEFAULT_WIDTH = 600;
const DEFAULT_HEIGHT = 280;
const MIN_WIDTH = 440;
const MIN_HEIGHT = 240;
const INSET = 8;

/** 预留屏幕边距；小屏下允许低于默认最小尺寸。 */
function limits(area) {
  return { left: area.x + INSET, top: area.y + INSET, right: area.x + area.width - INSET, bottom: area.y + area.height - INSET };
}
/** 将窗口坐标限制到可见区间。 */
const clamp = (value, minimum, maximum) => Math.min(Math.max(value, minimum), maximum);

/** 默认高度和手动缩放共用半屏上限；内容超出时在记录区内滚动。 */
function heightLimit(area) {
  return Math.max(1, Math.floor(area.height / 2));
}

/** 鼠标只用于选屏；窗口本身居中于所选屏幕工作区。 */
function centerInWorkArea(size, area) {
  const edge = limits(area);
  const width = Math.min(size.width, edge.right - edge.left);
  const height = Math.min(size.height, heightLimit(area));
  return {
    x: Math.round(area.x + (area.width - width) / 2),
    y: Math.round(area.y + (area.height - height) / 2),
    width,
    height,
  };
}

/** 基于按下时的矩形缩放，触及最小尺寸或边缘后不会累积漂移。 */
function resizeBounds(bounds, direction, deltaX, deltaY, area) {
  if (!['n', 's', 'e', 'w', 'ne', 'nw', 'se', 'sw'].includes(direction) || ![deltaX, deltaY].every(Number.isFinite)) return bounds;
  const edge = limits(area);
  const minimumWidth = Math.min(MIN_WIDTH, edge.right - edge.left);
  const maximumHeight = heightLimit(area);
  const minimumHeight = Math.min(MIN_HEIGHT, maximumHeight);
  let left = bounds.x, top = bounds.y, right = bounds.x + bounds.width, bottom = bounds.y + Math.min(bounds.height, maximumHeight);
  if (direction.includes('w')) left = clamp(bounds.x + deltaX, Math.min(edge.left, bounds.x), right - minimumWidth);
  if (direction.includes('e')) right = clamp(right + deltaX, left + minimumWidth, Math.max(edge.right, right));
  if (direction.includes('n')) top = clamp(bounds.y + deltaY, Math.max(Math.min(edge.top, bounds.y), bottom - maximumHeight), bottom - minimumHeight);
  if (direction.includes('s')) bottom = clamp(bottom + deltaY, top + minimumHeight, Math.min(Math.max(edge.bottom, bottom), top + maximumHeight));
  return { x: Math.round(left), y: Math.round(top), width: Math.round(right - left), height: Math.round(bottom - top) };
}

module.exports = { DEFAULT_WIDTH, DEFAULT_HEIGHT, MIN_WIDTH, MIN_HEIGHT, heightLimit, centerInWorkArea, resizeBounds };

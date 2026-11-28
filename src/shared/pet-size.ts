/** 从上游 pet-size.ts 迁入：占屏比例按人物本体计算，像素大小仍是画框上限。 */
import { HIT_BOX } from './constants.ts';

export const SIZE_PERCENT_DEFAULT = 20;
const BODY_WIDTH_RATIO = (HIT_BOX.x1 - HIT_BOX.x0) / 640;

/** 只接受有限正比例，拒绝字符串、空值和异常数值。 */
export function isValidSizePercent(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value) && value >= 1;
}

/** 将人物占屏宽度换算成带透明边缘的动画画框宽度。 */
export function resolvePetSizePx(sizePx: number, sizePercent: number | undefined, viewportWidthPx: number): number {
  const percent = sizePercent ?? SIZE_PERCENT_DEFAULT;
  if (!isValidSizePercent(percent) || !Number.isFinite(viewportWidthPx) || viewportWidthPx <= 0) return sizePx;
  return Math.min(sizePx, viewportWidthPx * percent / 100 / BODY_WIDTH_RATIO);
}

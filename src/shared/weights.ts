/** 从上游动作频率功能迁入：三项权重之外的剩余概率用于随机动作。 */
import type { Weights } from './types.ts';

export const WEIGHT_KEYS = ['idle', 'turn', 'move'] as const;

/** 从配置解析三个合法百分比，合计超过 100 的输入不能保存。 */
export function parseWeights(raw: unknown): Weights | undefined {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return undefined;
  const value = raw as Record<string, unknown>;
  const weights = { idle: Number(value.idle), turn: Number(value.turn), move: Number(value.move) };
  if (Object.values(weights).some(n => !Number.isFinite(n) || n < 0) || weights.idle + weights.turn + weights.move > 100) return undefined;
  return weights;
}

/** 随机动作占比只展示，不单独写入配置。 */
export function actionPercent(weights: Weights): number {
  return Math.max(0, 100 - weights.idle - weights.turn - weights.move);
}

/** 只夹取当前滑块，其他两项保持不变，不生成负的随机动作占比。 */
export function withWeight(weights: Weights, key: keyof Weights, value: number): Weights {
  const others = weights.idle + weights.turn + weights.move - weights[key];
  const rounded = Number.isFinite(value) ? Math.round(value) : 0;
  return { ...weights, [key]: Math.max(0, Math.min(rounded, 100 - others)) };
}

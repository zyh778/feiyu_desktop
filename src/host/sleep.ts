/** 从上游 SleepStore 的会话态语义迁入：重启即醒，不写入用户配置。 */
export interface SleepState {
  sleeping: boolean;
  animation?: string;
}

/** 宿主是睡眠状态的唯一来源，重复操作不重放动画或重复更新计数器。 */
export class SleepStore {
  private readonly pets = new Map<string, string>();
  private readonly onChange: (petId: string, state: SleepState) => void;

  /** 状态变化经现有 /state 通道推给桌宠，保持窗口重载后的一致性。 */
  constructor(onChange: (petId: string, state: SleepState) => void) {
    this.onChange = onChange;
  }

  /** 查询是否应跳过自动生成和外部动画。 */
  sleeping(petId: string): boolean {
    return this.pets.has(petId);
  }

  /** 入睡时固定本次休息动画，重复入睡为幂等操作。 */
  enter(petId: string, animation: string): boolean {
    if (this.pets.has(petId)) return false;
    this.pets.set(petId, animation);
    this.onChange(petId, { sleeping: true, animation });
    return true;
  }

  /** 唤醒不需要额外参数，未睡时保持不变。 */
  wake(petId: string): boolean {
    if (!this.pets.delete(petId)) return false;
    this.onChange(petId, { sleeping: false });
    return true;
  }
}

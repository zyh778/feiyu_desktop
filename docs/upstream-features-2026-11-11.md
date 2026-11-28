# 上游小功能迁入记录

历史核对日期：2026-11-11。上游：[PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet)。
源码固定到 [7f6cc57c68e2106f5aaf08dfd51dace6559b32c6](https://github.com/PC2005-cloud/dsh-pet/tree/7f6cc57c68e2106f5aaf08dfd51dace6559b32c6)，当时最近发布版本为 0.4.7。

## 本轮实现

| 功能 | 上游依据 | 当前独立版的接入方式 |
| --- | --- | --- |
| 睡眠与唤醒 | [睡觉功能提交](https://github.com/PC2005-cloud/dsh-pet/commit/3ec5f5f20db0aac55d8bd616b7f634cfdb4b44e4)、[SleepStore 源码](https://github.com/PC2005-cloud/dsh-pet/blob/7f6cc57c68e2106f5aaf08dfd51dace6559b32c6/dsh-pet/src/host/sleep.ts) | 会话内存状态、幂等 sleep/wake 接口；睡眠时暂停自动碎碎念并拒绝宠物事件，设置页/右键入睡、点击/设置页/右键唤醒 |
| 动作频率调节 | [设置页功能](https://github.com/PC2005-cloud/dsh-pet/commit/9fc6bb1a97859a96d31f9ed0ae838e21ec444c91)、[全局默认](https://github.com/PC2005-cloud/dsh-pet/commit/31aa345b11a18fc16d5fd35c42b8b9441071170e)、[纯计算](https://github.com/PC2005-cloud/dsh-pet/blob/7f6cc57c68e2106f5aaf08dfd51dace6559b32c6/dsh-pet/src/shared/weights.ts) | 待机/转向/移动三个百分比滑块，余量用于随机动作；校验总和不超过 100%，种类文件可覆盖全局频率 |
| 人物占屏比例 | [功能提交](https://github.com/PC2005-cloud/dsh-pet/commit/38306ec87993fce3c0495933ba5d52f0e7bf1797)、[尺寸换算](https://github.com/PC2005-cloud/dsh-pet/blob/7f6cc57c68e2106f5aaf08dfd51dace6559b32c6/dsh-pet/src/shared/pet-size.ts) | 默认人物本体占主屏宽度上限 20%；实际画框同时受原像素尺寸上限约束，命中区与透明余量一起更新 |
| 叶子项收起子菜单 | [修复提交](https://github.com/PC2005-cloud/dsh-pet/commit/b7abd740fd09a6def0428c797941026cc822aaa6) | 悬停同级叶子项时关闭旧子菜单链，保留跨菜单间隙的容错 |
| 桌宠画布原点 | [修复提交](https://github.com/PC2005-cloud/dsh-pet/commit/7f6cc57c68e2106f5aaf08dfd51dace6559b32c6) | `#root` 使用绝对定位与 `inset: 0`，避免 SVG 匿名行盒导致画面和命中区整体下移 |

## 适配范围

- 独立版继续使用现有 106 段动画；休息复用“原地小憩沉眠”，未增加或替换原动画文件。
- 本轮睡眠使用一个休息循环，不包含上游新素材中的三段入睡/循环/醒来动画、梦话或语音。
- 睡眠只在本次宿主运行中保留，退出重开后醒来；重载桌宠窗口仍从宿主状态恢复睡眠。
- 快捷问答属于独立助手，宠物休息时仍可使用。原有 Windows 支持、Markdown、公式、代码复制和手动窗口高度保留。
- 上游头像、语音、录音、吃白饭玩法和第三方扩展不在本轮范围。
- 上游代码沿用 MIT 署名，原角色及动画继续遵循上游素材许可；发行包同时携带项目 LICENSE 和 README。

## 验证入口

- `npm test`：配置读写、动作百分比、人物尺寸换算与睡眠状态。
- `node --experimental-strip-types --test src/host/config.test.ts`：已有配置合并和旧配置兼容回归。
- `npm run test:api`：真实本机接口检查睡眠保护、唤醒、异常输入拒绝和配置持久化。
- `npm run test:windows`：隔离窗口验证睡姿循环、点击唤醒、比例变化、菜单、设置控件，以及原有快捷问答与 Markdown。

Linux 安装包只在当前 Windows 环境做归档与资源检查，Linux 实机运行仍需在目标系统验证。

## 2026-11-28 追加迁入

本次核对上游最新提交为 [556547a](https://github.com/PC2005-cloud/dsh-pet/commit/556547af0c7fddb266b21f9e33662002288e5232)。从近期提交中迁入与独立桌宠直接相关的交互改进。

| 功能 | 上游依据 | 当前独立版的接入方式 |
| --- | --- | --- |
| 拖拽弹簧跟手开关 | [拖拽弹簧提交](https://github.com/PC2005-cloud/dsh-pet/commit/f11c23a39bee39e78c5fde48d714ec4bf14f7474) | `physics.dragSpring` 默认开启，设置页可切换为刚性实时跟随；旧配置缺失字段时保持弹簧行为，浏览器和 Electron Helper 共用校验与默认值 |
| 说话气泡点击收缩 | [气泡戳破提交](https://github.com/PC2005-cloud/dsh-pet/commit/1388ffc66bff2c99fd547efc0667b0c840890069) | Electron Helper 的说话气泡支持点击后 420 ms 收缩消失，动画结束才清理正文，重复点击和迟到计时器不会影响新台词 |
| 余额档位窄屏排版 | [余额气泡修复提交](https://github.com/PC2005-cloud/dsh-pet/commit/6d2dc949b2dc78c0a73247112971f90359a91c69) | 档位行改为左对齐并单独放宽气泡，避免窄窗口使用 `space-between` 产生过大的中间空白 |

快捷键输入改为设置页按键录入，按键映射代码位于 `desktop/shortcut-capture.mjs`，支持修饰键、空格、方向键和 F1-F24，并沿用原有 Electron 冲突回退逻辑。

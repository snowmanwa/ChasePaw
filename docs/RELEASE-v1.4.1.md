# ChasePaw v1.4.1 · Mica 设置、持久缓存与更顺滑的滚动

## 中文

### 新增与优化

- 在支持的 Windows 11 上使用系统 Mica 材质，其余环境使用原生不透明回退；保留四页布局、明暗主题、原主题指针的一键恢复。
- 基于时间推进的平滑滚轮动画，高精度余数、混合方向净距离、鼠标按下期间控件的位置及键盘焦点行为均保留。避免在静置时持续滚动计时或重绘；活动滚动为了过渡动画会消耗额外 CPU。
- 完整帧缓存 v10 与按需缓存 v2 依据动物素材的有效身份、尺寸、共享渲染器和架构隔离并持久保存，不自动按包数或磁盘体积淘汰有效缓存。切换动物时释放旧动物在内存中的活动资源；磁盘缓存保留并优先读取。旧 v9/v1 不能证明生产者身份时不直接复用，但保留磁盘文件，升级后首次可能重烘一次。
- 冷烘焙移入短生命周期原生子进程。目标切换、程序退出或清理导致取消时回收子进程；异常退出和权限不足报告错误，不提交不完整缓存；完成的缓存仍在磁盘。
- 「性能」页可查看已识别缓存文件数量与逻辑大小，确认清理后停止缓存写入、切换到实时渲染并删除已识别的缓存文件；不会跟随目录链接，保留偏好与无关文件，重启后仍实时模式直至手动重新启用缓存。

### 验证范围

| 项目 | 结果、口径 |
|---|---|
| 原生 x64 / ARM64 | [完整平滑候选](https://github.com/snowmanwa/ChasePaw/actions/runs/53305669188) 各 67 项通过、0 失败、1 明确忽略；包括真实 HWND 四页、滚轮反向及按下几何。 |
| 滚动 | [同机配对](https://github.com/snowmanwa/ChasePaw/actions/runs/53308744338) 通过，真实 96 DPI，布局测试含模拟 175%；CPU 绘制与输入路径证据，并非物理 DWM 合成／显示帧验证。 |
| 静置与关窗 | [独立配对](https://github.com/snowmanwa/ChasePaw/actions/runs/53310457084) 通过；完整烘焙就绪后关窗 60 秒时主进程私有内存读数 11.24→11.37 MiB（即时滚动→平滑滚动）。活动滚动 CPU 增加，不作普适性能保证。 |
| 完整缓存与子进程 | [冷烘焙生命周期](https://github.com/snowmanwa/ChasePaw/actions/runs/53300156790)、[快速切换复验](https://github.com/snowmanwa/ChasePaw/actions/runs/53301331781)、[旧淘汰阈值复验](https://github.com/snowmanwa/ChasePaw/actions/runs/53300283852)。黑猫/三花德文冷烘焙、黑猫回切命中、强杀及权限错误、快速切换回收均有独立实测；短时父子总内存仍可能上升。 |
| 手动清理 | [真实设置按钮与原生弹窗](https://github.com/snowmanwa/ChasePaw/actions/runs/53305449280) full/demand 两场景通过。取消不清理，确认停止真实子进程或按需 actor，保留非缓存、偏好与 junction，关窗 120 秒和重启后无写入。历史命名测试使用标记文件，并非所有旧格式真实文件；未注入真实 ACL 拒绝。 |

以上均是托管 Windows 原生环境、精确匹配的产品逻辑；不冒称实体 Windows 11、多显示器混合 DPI 或用户硬件的全面验收。测试记录在隔离分支，正式产品树不包含临时探针。早期 [v1.4.0 功能与验证](RELEASE-v1.4.0.md) 继续保留；本版未加入 Slint 原型或额外动作。

### 更新与安装

更新提醒启用时会检查稳定 Release，用户确认后安装。也可从 [官方发行页面](https://github.com/snowmanwa/ChasePaw/releases/tag/v1.4.1) 手动选择原生 x64 / ARM64 的独立 EXE、便携 ZIP 或 Setup。旧名 EXE 别名与新名同架构 EXE 字节相同；旧地址迁移兼容与 SHA-256 验证保持原规则。卸载保留偏好和缓存；系统指针恢复失败的卸载路径仍应中止。未经 Authenticode 签名，请核对官方 SHA-256。

## English

### Changes

- System Mica for eligible Windows 11 settings, with a native opaque fallback. Retains the four tabs, light/dark themes and one-click system pointer recovery.
- Time-based smooth scrolling with high-resolution wheel remainder, mixed-direction distance and stable click geometry. Active scrolling uses additional CPU for animation; idle scrolling does not continuously schedule paint.
- Persistent full-frame v10 and on-demand v2 disk caches are isolated by effective animal identity, size, renderer and architecture. Valid disk caches are not automatically evicted. Older unverifiable v9/v1 cache files are retained but may require one rebuild.
- Short-lived native cold-bake subprocess, cancellation/reaping, failure reporting and guarded final cache publication. Transient parent-plus-child memory can still rise.
- The Performance page reports recognized cache file count and logical size. Confirming cleanup stops writers and removes recognized caches without traversing reparse links, preserves preferences and unrelated files, and stays in live-render mode after restart until caching is manually re-enabled.

### Validation scope

- [Native x64 and ARM64](https://github.com/snowmanwa/ChasePaw/actions/runs/53305669188): 67 passed, zero failed, one explicitly ignored each, including actual HWND settings and wheel reversal/held-control geometry.
- [Paired scroll](https://github.com/snowmanwa/ChasePaw/actions/runs/53308744338): same hosted runner, actual 96 DPI with synthetic 175% layout cases; CPU paint/input-path evidence, not physical DWM presentation.
- [Idle and close](https://github.com/snowmanwa/ChasePaw/actions/runs/53310457084): in full-bake-ready tests, main-process private-memory reading at 60 seconds after closing settings was 11.24→11.37 MiB (immediate→smooth); active scrolling increases CPU work.
- [Cold-bake lifecycle](https://github.com/snowmanwa/ChasePaw/actions/runs/53300156790), [rapid cancellation retest](https://github.com/snowmanwa/ChasePaw/actions/runs/53301331781) and [old eviction threshold checks](https://github.com/snowmanwa/ChasePaw/actions/runs/53300283852) cover real child processes, disk cache hit, cancelled work and failure containment.
- [Actual cleanup modal and restart](https://github.com/snowmanwa/ChasePaw/actions/runs/53305449280): full/demand passed including cancellation, stopped writer, preserved unrelated/preferences/junction and no rebuild after 120 s and restart. Historical schema-name markers were not real old payloads; real ACL-denial injection was not performed.

These are hosted native tests, not a universal physical Windows 11/real-device performance or multi-display DPI guarantee. Diagnostic sources remain on isolated validation branches. Prior [v1.4.0 features](RELEASE-v1.4.0.md) remain; this release does not include the Slint prototype.

Download the matching architecture from the [official release](https://github.com/snowmanwa/ChasePaw/releases/tag/v1.4.1). Legacy aliases are byte-identical to the corresponding standalone EXEs. The unsigned binaries should be checked against official SHA-256 checksums. The per-user Setup preserves preferences/cache and retains fail-closed cursor recovery safeguards.

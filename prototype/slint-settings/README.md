# ChasePaw Slint 设置原型 · 阶段三 / Four pages, native preview, offline configuration

**独立界面验收原型，不是正式 ChasePaw 桌宠。** 基于已验收的阶段二，四页全开放，性能实测字段在核心未连接时显示 —，不虚构数据。默认不透明深色 Mica 相似材质，可切换浅色视觉。非 DWM Mica。顶栏导航居中、小型品牌；宠物大小显示「小 / 中 / 大」，实际值仍 55/78/116。

## 配置语义与原型状态

对照生产基线 aafddbdcb6d3dbd86203c75589abfc4d4da6ec2d 的 src/config.rs、src/settings_v13_pointer.rs、src/settings_v13_sections.rs、src/modern_settings.rs。正常入口只读加载原配置，需明确确认开启离线编辑且原核心/更新互斥 gate 不存在后才允许原子保存；即时字段保存为下次启动生效，草稿按 Apply 持久化。核心运行期间拒写。--demo / --qa 完全模拟、不访问配置。正式 v1.4.1 不存在跨进程热加载接口，因此实际系统指针、缓存清理、开机自启、桌宠暂停/试听和运行指标未连接，操作禁用。关闭 X 退出设置进程及短生命周期预览 worker。

| 原真实功能 | 生产字段 / 持久化键 | 默认 | 原型 |
|---|---|---|---|
| 动物外观 | coat / 第1 positional token (COAT_KEYS 15个key) | black | 卡片即时选择本地预览 |
| 宠物尺寸 | size / 第2 positional token | 78（中） | 小55、中78、大116 |
| 透明度 | opacity=10..100 | 100 | 预览滑杆 |
| 界面主题 | Windows系统明暗，无配置键 | 跟随系统 | 原型视觉切换，默认深色 |
| 模式 | pointer=0/1/2 | 1 System | 激光光标、系统指针、系统+红点；即时本地 |
| 自适应指针形状 | shapes / 第3 positional token | true | Laser专属，其他模式禁用且保值；草稿 |
| 主题开关 | cursor_theme / chasepaw_cursor_theme=0/1 | false | 明确确认整套17；成功状态模拟。独立于模式。非System或暂停演示时显示暂挂。关闭保留模式。一键恢复关闭主题并切回System。系统实际恢复、故障、权限、备份事务未执行或伪造。 |
| 角色 / 预览尺寸 | PointerPreview.role / .size，无配置键 | 0 / 32 DIP | 17可选角色，32/48/64 DIP，只改预览 |
| 互动增强 | enhanced_interaction=0/1 | false | 共用底栏总开关，草稿 |
| 自动静默 | auto_quiet / autoquiet=0/1 | true | 共用底栏草稿 |
| 音效 | sounds=0/1 | true | 共用底栏草稿；试听仅示意，无音效 |
| 暂停快捷键 | pause_hotkey / chasepaw_pause_hotkey=0/1 | false | 草稿，独立于增强，不注册快捷键 |
| 录屏时隐藏宠物 | hide_capture / chasepaw_hide_capture=0/1 | false | 草稿；不调用捕获接口 |
| 弹性逗猫棒 | cat_wand / chasepaw_cat_wand=0/1 | false | 草稿；仅正式版普通System且主题off适用 |
| 真实落脚爪印 | pawprints / chasepaw_pawprints=0/1 | false | 草稿；黑猫实验 |
| 原创生活动作 | fun_actions / chasepaw_fun_actions=0/1 | false | 草稿；黑/橘猫实验 |
| 增强文字与候选框避让 | advanced_text_avoidance / chasepaw_advanced_text_avoidance=0/1 | false | 草稿；不读取输入内容 |
| 情境拖拽识别 | contextual_drag / chasepaw_contextual_drag=0/1 | false | 草稿；未知场景保留原行为 |
| 紧密跟随 | tight_follow / tightfollow | false | 草稿，五支持动物专属 |
| 坐姿后直接跟随 | tight_sit / tightsit | true | 草稿，主开关控制可编辑 |
| 趴姿后直接跟随 | tight_prone / tightprone | true | 同上 |
| 睡醒后跳过伸展和慢追 | tight_wake / tightwake | true | 同上 |
| 停步后就近休息 | tight_rest / tightrest | false | 同上 |
| 眩晕转圈时继续跟随 | tight_dizzy / tightdizzy | false | 同上 |
| 三花德文加快下板 | tight_board / tightboard | false | 同上 |
| 语言 | english / language=en 或 zh-Hans | zh-Hans | 中文原型；草稿 Apply 提交语言，界面切换中英文 |
| 性能/缓存/更新/启动项 | rate、baked、cache_on_demand、updates、独立启动项 | 原值不变 | 三帧率、三缓存模式、更新提醒为草稿；实际自启、缓存、核心指标未连接 |

支持紧密跟随的 coat index 为 0/1/12/13/14。关闭主开关或切不支持动物仅禁控件，保留所有子项值。七个新互动彼此独立，增强关闭也可作为草稿选择；底栏应用只在草稿变化时可点击，并确认本窗口草稿，不能覆盖即时选择或系统主题模拟结果。短按、双击、长按/推球、绕圈、I-beam原透明度约32%淡化是只读行为说明，生产没有逐动作开关/淡化比例旋钮，原型不虚构。暂停预览、试听预览是本窗口演示，不操作桌宠。正常模式无核心连接时禁用即时桌宠操作，草稿 Apply 只保存配置并下次启动生效；运行指标和实际更新操作未连接。

## 精确原生指针渲染

直接引用同一仓库 src/cursor_theme_art.rs 原始纯 Rust 矢量代码（生产基线 blob e46c71c1377a3b42f3c746253077b23bdaacee92，与v1.2视觉定版一致）。原画4×面积采样，17卡片以 48 DIP×实际窗口渲染比例直接生成物理像素，单个预览使用 32/48/64 DIP 对应实际物理px；4通道预乘 RGBA 直接传给 Slint，不进行低分辨率位图放大，不改热点。60Hz逻辑8 jiffies/帧，Busy/Background各8帧，仅选中该角色且系统动画开启、未暂停时使用单调时间推进；网格静图，其他页无动画。每次 DPI/角色变化按需更新，离指针页释放自己的图像引用和帧计时状态；仅为当前(role,物理尺寸)按需保留至多8帧、第二圈复用；换角色/尺寸/DPI清除原帧，不预生成17×3×8帧，不声明Slint内部缓存一定即时清空。普通系统主题永不被替换。

## 原生高清动物选择预览（按需静态 Sit）

原型沿用15张真实 v0.8 Sit静态渲染帧，smooth采样且不替换画风；在放大比例仍可能暴露原256px图的边缘。阶段三或专门整合阶段，应让独立设置进程基于当前选中动物、姿态、预览可用DIP、当前实际窗口DPI计算实际像素渲染尺寸，调用原生渲染/隔离worker填充有界的预乘像素缓冲，绝不按小缩略图放大。原 Win32 曾以固定160px缩略图直接AlphaBlend拉伸；D2D原本已经是PER_PRIMITIVE AA、B8G8R8A8预乘。下一步用有界D2D采样画布（≤2048，采样scale≤4.64）确保完整alpha bbox后做premul Lanczos降到目标物理px，按需提交1:1 Slint Image::from_rgba8_premultiplied；仅交换B/R。对照原图验证透明边缘抗锯齿与白色轮廓本体，禁止双重预乘/粗糙毛边。动画按真实状态开关、系统减少动画、不可见时暂停，在同一有界像素缓冲或最少双缓冲更新；换动物/页面时取消旧任务，拒绝陈旧DPI/代际结果，关闭独立进程释放资源。只传必要标识和值；不在预览渲染层接触系统指针、配置、核心桌宠状态。实体Win11 100/125/150/175/200%检查边缘、点击、滚动、跨屏、内存和CPU。本阶段实际实现独立短生命周期原生D2D worker、同源资产、按所选尺寸实时异步生成、取消代际、物理像素与预乘合成验证。默认静态Sit姿态，不宣称持续真实动画。上段后续动态契约仅为设计方向。

## 构建、许可与证据

Rust 1.96.0+，固定 Slint 1.19.1 + locked Cargo.lock，slint-build仅AOT编译声明式.slint；Winit + Rust software renderer（std/backend-winit/renderer-software/compat-1-18），无Qt/Skia C++/FemtoVG/WGPU/WebView/interpreter。新增依赖仅 serde_json / sha2 / flate2 / crc32fast / raw-window-handle / windows Rust API绑定及其依赖，复用已有动物原生渲染，实际锁定依赖与许可见产物；无外部素材。保留MIT项目许可及原始猫角色、动画引擎 @bitan_builds · https://catcursor.space/ 致谢；Slint 选择 [Royalty-free 2.0](https://slint.dev/legal/royalty-free/2.0/)，顶层关于包含官方AboutSlint，供应方许可和活跃依赖清单随产物。

构建：从仓库 prototype/slint-settings 目录运行 cargo build --release --locked --target x86_64-pc-windows-msvc。独立 QA 工作流只针对 qa/slint-settings-prototype；原型引用仓库现有矢量源，不修改任何生产文件。QA运行真实Winit窗口，Slint场景事件覆盖控件动作/键盘与原像素值；原生滚轮排队 Win32 WM_MOUSEWHEEL 给自身HWND，实际路径60 DIP/120delta；并非物理鼠标、屏幕截图或DWM帧率。截图是 renderer readback。使用 SLINT_SCALE_FACTOR=1.75 明确模拟 175%渲染比例，宿主物理DPI单列，实体跨屏未验。临时系统动画开关仅 disposable GitHub-hosted CI 会话，读回验证并恢复原值；普通EXE仅只读系统偏好。

正常启动依据Windows主屏工作区与非客户区尺寸限幅居中，最小820×500 DIP，不缩小字体；工作区小于最小尺寸不能宣称完整适配。真实 Win11、多显示器DPI和生产桌宠开关/运行性能留后续实测。

## 未完成的运行态接入

v1.4.1正式进程无跨进程 reload/ACK，且未获新核心 IPC 修改授权。此版本仅离线真实配置（显式确认、原子提交、下次启动生效）与真实 HQ 选择预览；实际系统指针、主题恢复、缓存清理、启动项、暂停、音效、性能实时数据均未连接，无模拟写入。不得发布为完整阶段三或替换正式核心。

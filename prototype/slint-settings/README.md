# ChasePaw Slint 设置原型 · 阶段一 / Appearance only

**仅供界面验收，不是 ChasePaw v1.4.1 或桌宠主程序。**
阶段门：此版只有外观页。指针、互动、性能均明确锁定为后续阶段。
可切换 15 款真实动物、尺寸 55/78/116、透明度 10–100，以及默认深色/浅色预览。
左栏即时呈现当前选择，使用原项目预渲染 Sit 帧及普通指针图，非实时桌宠动画；
256px 原始预览图可能在极大 DPI 下放大，正式高分屏矢量实时预览属于后续接入。
仅预览变化使用短动画，并读取 Windows 减少动画偏好；无常驻任务。
Slint ScrollView 处理滚动；静态、完全不透明的 Mica 相似色调，**非 DWM Mica**。

## 已有配置的语义映射（只演示、不读写）

| 外观设置 | 生产 `src/config.rs` | 原型 |
|---|---|---|
| 动物外观 | `Settings.coat`，preferences 第1 positional token，沿用 `COAT_KEYS` 15 个 key | `pet-index` + `selected-key`，卡片立即更新预览 |
| 宠物尺寸 | `Settings.size`，preferences 第2 positional token (55/78/116) | `pet-size` |
| 透明度 | `Settings.opacity`，`opacity=10..100` | `pet-opacity` |
| 界面主题 | v1.4.1 界面跟随 Windows 系统明暗，无配置键 | `dark-mode` 只用于原型验收（默认深色） |
| 左栏试听/暂停、实际指针模式、公共底栏全局偏好、真实 Apply | 涉及宠物和 App、不是外观字段 | 后续阶段；此版仅应用/恢复本窗口演示值 |

原型 UI 不读真实配置，不访问或安装系统指针，不启动桌宠、缓存 worker、更新器，
不触发系统热键，不拥有任何老程序的 IPC；正常关闭 X 结束该独立进程。主项目和配置
格式保持不变，阶段三再考虑安全持久化。当前 Slint 实际画面由 `ui/settings.slint`
和独立 `ui/tokens.slint` 编译，后者包含色彩/不透明材质、间距、圆角、字体字号、
动画 duration 等可复用令牌。

## 构建与依赖
Rust 1.96.0+ (传递依赖 parlance 0.1.2 要求 1.96；Slint 本身最低 1.95)，Slint 1.19.1 固定，`slint-build` 仅构建时编译声明式 .slint → Rust。
`cargo build --release --target x86_64-pc-windows-msvc`
运行时仅 `std, backend-winit, renderer-software, compat-1-18`，
固定 `winit-software`。无 WebView、Qt、Skia C++、FemtoVG、WGPU 或 interpreter。
不嵌入字体，使用 Windows Microsoft YaHei UI 和 Slint DPI 适配。
新增直接依赖仅运行时 Slint、构建时 Slint-build；Cargo.lock、解析后的实际目标
依赖及许可清单随 QA 产物。禁止 GPL-only 依赖；Slint 选择下述 royalty-free 许可。

项目原 MIT license 不变。Slint 使用
[Slint Royalty-free Desktop, Mobile, and Web Applications License 2.0](https://slint.dev/legal/royalty-free/2.0/)。
顶层关于可打开官方 AboutSlint 徽章，发行包保留供应方许可 notices。原始猫角色及引擎：
@bitan_builds · <https://catcursor.space/>；素材为项目先前已验证的真实渲染，
见 `assets/asset-manifest.json`（SHA256、原始 Git blob、渲染来源）。只复制许可内的已有素材。

## QA / 验收证据
`chasepaw-settings-prototype.exe --qa <dir>` 通过真实 Win32/winit 窗口运行，
直接注入 Slint 原生场景事件（不模拟物理鼠标），输出软件 renderer readback 截图、
offset CSV、事件和帧偏移结果；非屏幕/DWM present timing。
相同生产入口的独立 PS 监测启动到响应 HWND（不是首次可见呈现）、Private Bytes、
Working Set、CPU 时间及关闭退出。记录 GetDpiForWindow；另以 `SLINT_SCALE_FACTOR=1.75`
呈现 175% **渲染比例模拟**，实际宿主 DPI 单独列出。用户实体 175%、跨屏、多显
应独立验证，不冒称物理实测或实际桌宠性能。

正常启动以只读 Windows 工作区与 DPI/非客户区窗口框度量限制初始尺寸并居中；
不缩小字体，紧凑视口保留真实滚动。过小工作区若低于 820×500 DIP minimum，
明确不能保证一次显示全窗口。物理多屏、真实 175% 仍须实体设备另验。

QA 专用脚本只允许在 disposable GitHub-hosted Windows CI VM 临时切换会话
动画偏好、逐次读取验证并 `finally` 恢复原值（fWinIni=0 不改持久设置）。
普通 EXE 仅只读系统动画偏好。两个动画模式 × 两个受控渲染比例均检查
单格、连续 3×60 DIP、反向与连续中的反向、紧凑尺寸以及明确的逻辑场景偏移。
实际 Win32 HWND 由 PID/可见非零客户区确认，记录 client/outer/workarea/DPI。

紧凑高度 500 DIP 下仅收缩预览区域，不缩字体；右侧 ScrollView 保持可滚动，Tab 焦点自动进入视口，底栏仍固定可达。

Slint 1.19.1 公开 WindowEvent::PointerScrolled 转换为 Cancelled phase，直接移动内容，**不能据此判定 Winit 平滑轮滚动**。QA仅用其确定性场景定位；实际滚动验收通过同进程原生 HWND 的 Win32 WM_MOUSEMOVE/WM_MOUSEWHEEL 排队进入 Winit 正常事件链，每格 120 wheel delta 产生 60 logical DIP。该方法不移动物理鼠标、不向其他进程发送输入，绝不冒称物理鼠标/DWM呈现。

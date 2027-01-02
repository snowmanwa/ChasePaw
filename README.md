# ChasePaw · Windows v1.4.1

[中文](#中文) | [English](#english) | [English README](README.en.md)

[![Release v1.4.1](https://img.shields.io/badge/Release-v1.4.1-2176ae)](https://github.com/snowmanwa/ChasePaw/releases/tag/v1.4.1)
![Rust + Win32 + Direct2D](https://img.shields.io/badge/Rust-Win32%20%2B%20Direct2D-e7825d)
[![MIT](https://img.shields.io/badge/License-MIT-green)](LICENSE)

## 中文

ChasePaw（原 CatCursor Rust）是基于 Rust + Win32 + Direct2D 的轻量原生 Windows 桌宠。15 款动物实时生成姿态及绘制命令，不使用 Electron、WebView2 或预制动画帧。

> **仓库地址过渡：** v1.3.0 支持原地址 `snowmanwa/CatCursor-Windows-rust` 和已更名后的 `snowmanwa/ChasePaw`，验证同一 GitHub repository ID。当前正式版为 v1.4.1；改名前的旧客户端若无法跨地址自动更新，可从官方发行页手动下载。[迁移与兼容说明](docs/REPOSITORY-MIGRATION-v1.3.md)

### 动作展示 · 原生渲染

| 追逐激光 | 推毛球 |
|:---:|:---:|
| ![猫追逐激光](docs/gifs/laser-chase.gif) | ![猫推毛球](docs/gifs/yarn-ball.gif) |
| **舔爪洗脸** · 5.9 秒 | **追尾巴** · 3 秒 |
| ![猫舔爪洗脸](docs/gifs/groom.gif) | ![猫追尾巴](docs/gifs/tail-chase.gif) |

前两段来自真实 Windows 原生渲染与受控输入录制；后两段为原生姿态预览（追尾按 3 秒节奏展示）。全部使用项目自身动物与动画，不依赖外部动画帧。生活动作仅黑猫、橘猫可选，默认关闭。

### v1.4.1 更新

- 设置窗口改用支持系统 Mica 的 Windows 11 原生材质，其余环境回退原生不透明样式；四页布局、明暗主题与一键恢复系统指针保留。滚轮增加时间驱动的平滑过渡，保留高精度余数与反向滚动距离，按住控件时不移动点击区域。
- 本地帧缓存按动物有效身份、规格、渲染器及架构持久复用，不再自动淘汰有效磁盘缓存。关闭设置或切换动物及时卸下旧的内存资源；旧格式无法验证身份时首次需重建，旧文件仍保留。
- 完整冷烘焙改为短生命周期独立进程；性能页支持查看已识别缓存数量、逻辑大小，确认后停止写入、切实时模式并清理。手动重新启用缓存前不会自动重建。
- 同机 hosted Windows 验证了实际窗口滚动、切换、清理、冷烘焙取消及缓存复用。完整烘焙已就绪后关窗60秒时主进程私有内存读数为 11.24→11.37 MiB（平滑滚动前→后，同机对比）；主动滚动需额外 CPU。详见[本版验收范围](docs/RELEASE-v1.4.1.md)，不代表实体设备性能保证。

### v1.4.0 更新

- 保留现有原生动物、四页设置、旧完整烘焙和指针安全恢复。增加按需精确帧缓存（默认关闭；与原完整烘焙/实时渲染互斥）、同一画面只移动的 DIB 优化、自适应刷新与性能页指标。
- 原生资产加载及多显示器移动逻辑优化。可选增强文字/候选框避让、情境拖拽、Ctrl+Alt+P 暂停快捷键、捕获排除、弹性逗猫棒和黑猫步态落脚爪印。新增选项默认关闭；捕获排除只支持 Windows 提供的相关 API，失败会明确报告并回退。
- 黑猫、橘猫可在「设置 → 互动」打开「原创生活动作（黑猫/橘猫实验）」，默认关闭。光标安静时可能出现舔爪洗脸（5.9 秒）或追尾（3 秒）；停顿后把光标移远可触发短扑（1.3 秒），停在未与另一块屏幕相接的外侧边缘可触发贴墙伸展（2.8 秒）。空间不足或输入打断时继续普通跟随。其他 13 款动物保持原动作。

### 下载 v1.4.1

| 下载 | Windows x64 | Windows ARM64 (原生) |
|---|---|---|
| 独立 EXE | [EXE](https://github.com/snowmanwa/ChasePaw/releases/download/v1.4.1/ChasePaw-v1.4.1-Windows-x64.exe) | [EXE](https://github.com/snowmanwa/ChasePaw/releases/download/v1.4.1/ChasePaw-v1.4.1-Windows-arm64.exe) |
| 便携 ZIP | [ZIP](https://github.com/snowmanwa/ChasePaw/releases/download/v1.4.1/ChasePaw-v1.4.1-Windows-x64.zip) | [ZIP](https://github.com/snowmanwa/ChasePaw/releases/download/v1.4.1/ChasePaw-v1.4.1-Windows-arm64.zip) |
| 安装包 | [Setup.exe](https://github.com/snowmanwa/ChasePaw/releases/download/v1.4.1/ChasePaw-v1.4.1-Windows-x64-Setup.exe) | [Setup.exe](https://github.com/snowmanwa/ChasePaw/releases/download/v1.4.1/ChasePaw-v1.4.1-Windows-arm64-Setup.exe) |

[发行页面](https://github.com/snowmanwa/ChasePaw/releases/tag/v1.4.1) · [更新与验收说明](docs/RELEASE-v1.4.1.md) · [SHA-256 校验](https://github.com/snowmanwa/ChasePaw/releases/download/v1.4.1/SHA256SUMS.txt) · [构建清单](https://github.com/snowmanwa/ChasePaw/releases/download/v1.4.1/build-manifest.json)

### v1.3 已有功能与优化

- 原生设置窗口重新布局为「外观 / 指针 / 互动 / 性能」四页，当时引入毛玻璃（v1.4.1 改用 Mica）、独立滚动、明暗主题及原有即时生效／应用语义。
- 15 款动物及17款猫系指针真实预览；32/48/64 DIP 指针尺寸仅供预览，不修改 Windows 实际大小。指针主题独立开关默认关闭，仍提供一键恢复系统指针。
- 设置预览在短命隔离进程完成，关窗不再让桌宠进程常驻预览渲染资源。同机热烘焙示例中关窗主进程+守护平均私有内存 **27.97 → 21.00 MiB（−24.9%）**。
- 修复主题指针开启时松开推球鼠标键的短暂停顿：拖拽不再反复卸载、重装完整系统指针主题，原有安全恢复边界保留。
- 更新器兼容同一官方仓库的双地址，保持 SHA-256、架构、旧 EXE 别名及安全更新协议。精简公开源码目录，历史测试证据仍可从固定历史提交查看。

性能数据为云端同机实际场景，不是所有硬件、DPI 或实体 Windows 11 的保证。最终支持范围与未覆盖项见[发行说明](docs/RELEASE-v1.4.1.md)。

### 15 款动物 / Pets

![15 款原生渲染图](docs/v09-15-native-pets.png)

黑猫、橘猫、三花猫、金渐层、熊喵喵、耄耋、小狗、巴哥犬、腊肠犬、金毛、金丝熊、灰兔、银渐层、三花德文、蓝灰英长。

### 使用与兼容

- 选择与设备匹配的原生 x64 或 ARM64。旧名 `CatCursor-Rust` EXE 与同架构 ChasePaw EXE 逐字节相同，仅作更新兼容。
- 旧 Setup 经仅 EXE 更新后，须使用支持安全恢复的新版 Setup 覆盖安装后才能启用主题；便携版独立运行。卸载主题恢复失败会中止并保留程序和恢复记录。
- 回退前先退出程序及关闭自启动。按用户安装的 Setup 卸载保留偏好及缓存。发行物无 Authenticode 签名，请核对官方 SHA-256。

## English

ChasePaw is an independent native Windows desktop pet. v1.4.1 brings Mica settings, smooth scrolling, persistent caches and isolated cold baking; v1.4 also adds optional original life actions for black and orange cats, improved native presentation and caching, and optional interaction enhancements while preserving the four-tab settings and system-cursor recovery. See the [English README](README.en.md) and [release notes](docs/RELEASE-v1.4.1.md#english).

## Build from source / 源码构建

Windows + Visual Studio MSVC Build Tools + Windows SDK + Rust:

```powershell
.\build-windows.ps1 -TargetArch x64
.\build-windows.ps1 -TargetArch arm64
```

[安装器说明](installer/README.md) · [发布规范](docs/RELEASING.md)。历史独立验证保留在 Git 历史，未加入新版产品源码目录。Rust 内部安全单测不编入发行 EXE。

## License / 致谢

猫咪形象与原始动画引擎由 [@bitan_builds](https://x.com/bitan_builds) 创作，欢迎通过 [CatCursor 正版官网](https://www.catcursor.space/) 支持原作。本仓库为独立社区 Rust 移植版，并非官方发行版本。

The original cat character and animation engine were created by [@bitan_builds](https://x.com/bitan_builds). Please support the original creator at the [official CatCursor website](https://www.catcursor.space/). This repository is an independent community Rust port, not an official release.

[MIT](LICENSE). 感谢 [libook/CatCursor-Windows](https://github.com/libook/CatCursor-Windows)、[ICLiuLi/Meowse](https://github.com/ICLiuLi/Meowse) (formerly CatCursor4Win)（MIT）、[SpaceX-Vision/CatCursor](https://github.com/SpaceX-Vision/CatCursor) 与社区贡献者。第三方许可：[NOTICE.md](NOTICE.md)。

感谢 [ICLiuLi/Meowse](https://github.com/ICLiuLi/Meowse) 和 [Nemo-TuTu/CatCursor-Native](https://github.com/Nemo-TuTu/CatCursor-Native)（MIT）为 v1.4 缓存、呈现、更新调度、多屏和原生交互优化提供设计参考。详见 [NOTICE.md](NOTICE.md)。

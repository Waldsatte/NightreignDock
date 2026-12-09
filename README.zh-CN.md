<div align="center">

<img src="src-tauri/icons/icon.png" alt="Nightreign Dock" width="84" />

# Nightreign Dock

《艾尔登法环：黑夜君临》（ELDEN RING NIGHTREIGN）整合包启动器。

[下载](https://github.com/Waldsatte/NightreignDock/releases) · [问题反馈](https://github.com/Waldsatte/NightreignDock/issues) · [English](README.md)

</div>

Nightreign Dock（NRD）为《艾尔登法环：黑夜君临》的每个整合包提供独立隔离的运行实例，各自维护模组、加载顺序与存档。选定整合包点击「启动游戏」即可游玩，切换整合包互不干扰。

- **独立存档与自动备份**：每个整合包使用独立存档文件，不改写原版存档。每次启动前与退出后自动备份，支持一键回滚历史进度。
- **拖拽导入**：将整合包文件夹、`.zip` 压缩包或 `.nrpack` 文件拖入窗口即可导入。
- **模组管理**：在「模组」页自由启用、停用与调整加载顺序，也可随时向现有整合包添加新模组。
- **联机指纹校验**：5 段联机指纹分别覆盖游戏本体、Mod Engine 3、模组内容、DLL 与联机设置。联机前与队友核对，即可快速定位差异所在。
- **无缝联机设置**：在「联机设置」页直接调整敌人血量、伤害等倍率参数。
- **整合包导出与分享**：将整理好的整合包导出为 `.nrpack`，队友导入后即可获得完全一致的内容与加载顺序。
- **Mod Engine 3 一键管理**：在「更新」页直接从官方 GitHub Releases 安装与更新 Mod Engine 3。

## 下载与安装

从 [Releases](https://github.com/Waldsatte/NightreignDock/releases) 下载 `NightreignDock-Setup-x.y.z.exe` 并运行安装。

- 系统要求：Windows 10 / 11（64 位），Steam 正版《艾尔登法环：黑夜君临》（ELDEN RING NIGHTREIGN）。
- 安装于当前用户目录，无需管理员权限。
- 卸载仅移除程序本身；整合包库、存档与配置均会保留，重新安装后可自动接续使用。

## 运行边界

- 不修改游戏安装目录，不写入原版存档 `NR0000.sl2`。
- 所有整合包均以离线模式启动，不连接官方联机服务器。
- 安装包不附带任何模组、Mod Engine 3 或游戏文件，仅使用本地已有文件。

## 从源码构建

需要 Rust（stable）与 Windows 平台的 WebView2。

```powershell
cd src-tauri
cargo build --release
```

安装程序脚本位于 `installer/`。运行 `installer/build.ps1` 将自动构建 NRD 并打包安装程序，产物输出至 `dist/`。

## 致谢

- [Mod Engine 3](https://github.com/garyttierney/me3)：MIT / Apache-2.0
- Seamless Co-op（黑夜君临版）：LukeYui
- 思源宋体、Cormorant Garamond：SIL Open Font License 1.1
- [Lucide](https://lucide.dev) 图标：ISC
- [Tauri](https://tauri.app)：MIT / Apache-2.0

## 免责声明

Nightreign Dock 为非官方第三方工具，与 FromSoftware 及 Bandai Namco 无关，亦未获其授权或认可。《艾尔登法环：黑夜君临》（ELDEN RING NIGHTREIGN）为 FromSoftware / Bandai Namco 的注册商标。

## 开源许可

[MIT](LICENSE)

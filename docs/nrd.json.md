# nrd.json 格式说明（nrd/1）

在整合包或模组的根目录放置 `nrd.json`，Nightreign Dock 导入时将按清单声明安装，不再自动推断目录结构。导出整合包（`.nrpack`）时，NRD 也会自动生成该清单。

## 整合包

```json
{
  "format": "nrd/1",
  "name": "我的整合包",
  "version": "1.2.0",
  "author": "作者名",
  "seamless": "SeamlessCoop",
  "mods": [
    { "name": "武器平衡", "packages": ["mods/balance"] },
    { "name": "新 Boss", "packages": ["mods/boss"], "natives": ["mods/boss/dll/boss.dll"] },
    { "name": "画面增强", "natives": ["dll/reshade_helper.dll"], "enabled": false }
  ]
}
```

## 单个模组

省略 `mods`，直接声明 `packages` 或 `natives`：

```json
{
  "format": "nrd/1",
  "name": "武器平衡",
  "version": "0.3",
  "packages": ["mod"]
}
```

若需将一个模组拆分为多个可独立开关的子项，请按整合包格式使用 `mods`。

## 字段

| 字段 | 必填 | 说明 |
|---|---|---|
| `format` | 是 | 固定为 `"nrd/1"` |
| `name` | 是 | 显示名称，与 `version` 一同展示 |
| `version` | | 版本号 |
| `author` | | 作者 |
| `seamless` | | 无缝联机目录路径（需包含 `nrsc.dll`），仅对整合包生效 |
| `mods` | | 模组列表，按加载顺序排列；若多个模组修改同一文件，排在后者优先 |
| `mods[].name` | | 模组名称，省略时默认取文件夹名 |
| `mods[].packages` | | 资源包目录列表，包含与游戏目录同结构的 `regulation.bin`、`parts/`、`msg/` 等文件 |
| `mods[].natives` | | DLL 文件路径列表，按顺序加载 |
| `mods[].enabled` | | 默认是否启用，默认为 `true` |
| `mods[].locked` | | 设为 `true` 时锁定该模组，禁止在界面中关闭（适用于被其他模组依赖的基础组件） |
| `packages` / `natives` | | 单个模组的简写字段，语义同上 |

## 规则

- 所有路径均相对于 `nrd.json` 所在目录，支持 `/` 与 `\`，不允许使用 `..` 越界或填写绝对路径。
- 声明的路径必须存在，否则导入时会中止并提示缺失项。
- 多个模组同时包含 `regulation.bin` 时，NRD 将按参数行执行三方合并：互不冲突的改动全部保留，冲突处以加载顺序靠后者为准，并在「模组」页标出覆盖数量。
- 未识别的字段将被忽略，以保证向后兼容。
- 兼容旧版 `nrpack/1` 清单格式。

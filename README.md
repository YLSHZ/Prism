# Prism

> 液态玻璃风格的 Windows 本地文件搜索工具。Rust + Tauri，毫秒级检索，增量索引，实时监听磁盘变化。

一个跑在本机的轻量文件搜索工具：全盘建立索引后，输入几个字符就能瞬间找到文件；文件新增、删除、改名会被自动感知，**不需要点任何刷新按钮**。

## 特性

- **毫秒级检索**：多磁盘并行扫描，搜索只排序前 N 条（部分选择排序），结果即时返回。
- **增量索引**：以目录 mtime 为基线判断变更，重扫只处理变动的目录，不再全量重来。
- **实时监听**：基于 `ReadDirectoryChangesW` 的递归监听，索引随文件系统变化自动更新，零轮询、零额外读盘。
- **缓存复用**：索引落盘为二进制缓存（`index-cache/`），下次启动直接加载；启动时在后台线程加载，窗口不会卡成"未响应"。
- **液态玻璃界面**：深色玻璃拟态（Liquid Glass）自绘无边框窗口，蓝紫渐变、模糊光晕，与系统原生控件观感区分明显。
- **本地优先**：不联网、不上传任何文件名或路径，索引与收藏、历史都存在本机 exe 同级目录。

## 技术栈

| 层 | 方案 |
| --- | --- |
| 后端 | Rust（`walkdir` 风格自实现遍历、`rayon` 并行、`bincode` 缓存、`windows-sys` 调用 Win32 API） |
| 桌面外壳 | Tauri 2（原生窗口 + WebView2 渲染前端） |
| 前端 | 原生 HTML / CSS / JavaScript，无框架、无构建步骤 |
| 打包 | Inno Setup 7 安装器（内置 WebView2 离线运行时） |

## 目录结构

```
.
├── src-tauri/               # Rust 后端
│   ├── src/
│   │   ├── main.rs         # 入口
│   │   ├── lib.rs          # Tauri 命令注册、事件
│   │   ├── search.rs       # 索引、缓存、监听、搜索核心
│   │   └── types.rs        # 数据结构
│   ├── capabilities/       # Tauri 权限
│   ├── icons/              # 图标（由脚本生成，见下文）
│   ├── Cargo.toml
│   └── tauri.conf.json
├── ui/                     # 前端（直接作为 frontendDist）
│   ├── index.html
│   ├── css/style.css
│   └── js/app.js
├── installer/              # Inno Setup 打包与素材脚本
│   ├── installer.iss
│   └── gen_assets.py
├── assets/icon.svg         # 图标源文件
└── scripts/init-icons.ps1  # 生成各尺寸图标
```

## 本地构建

环境要求：

- Windows 10/11 x64
- Rust（1.77+），建议用 MSVC 或 GNU 工具链
- Node.js（仅用于生成图标，`npx`）
- WebView2 运行时（Win11 自带；Win10 多数已随 Edge 更新安装）

```powershell
# 1. 生成图标（仓库不提交二进制图标）
powershell -ExecutionPolicy Bypass -File scripts/init-icons.ps1

# 2. 编译
cd src-tauri
cargo build --release

# 产物
# src-tauri\target\release\prism.exe
```

首次构建会生成 `Cargo.lock`。把 `prism.exe` 与 `WebView2Loader.dll`（与 exe 同目录）放在一起即可直接运行。

## 打包安装包

安装包用 Inno Setup 7 构建，脚本在 `installer/installer.iss`。它会把主程序、`WebView2Loader.dll` 和一份 **WebView2 离线安装器**打进同一个 setup，安装时检测目标机是否有 WebView2 运行时，缺失则自动静默安装。

```powershell
# 1. 下载 WebView2 离线安装器（约 280 MB）
#    https://go.microsoft.com/fwlink/?linkid=2124701
#    保存为 installer/MicrosoftEdgeWebView2RuntimeInstallerX64.exe

# 2. 生成安装器品牌素材（可选，仓库未提交 png）
python installer/gen_assets.py

# 3. 编译安装包（需已安装 Inno Setup 7）
"C:\Program Files\Inno Setup 7\ISCC.exe" installer\installer.iss
```

产物为 `dist/prism-setup.exe`。**安装包体积约 287 MiB**，其中 281 MB 是 WebView2 运行时本体。

## 下载

预编译安装包发布在 [Releases](https://github.com/YLSHZ/prism/releases)。安装包不进仓库——GitHub 对仓库内单文件有 100 MiB 硬限制，二进制产物一律走 Releases（单个附件上限 2 GiB）。

## 性能设计要点

早期版本有三个明显卡顿，现已针对性处理：

1. **启动未响应** —— 原来在主线程同步反序列化数百 MB 索引缓存。改为后台线程逐盘加载，加载完成后通过 `index://changed` 事件通知前端。
2. **按键卡顿** —— 原来每次搜索都对全量结果做完整排序。改为 `select_nth_unstable_by` 取前 N 条再对 N 条排序。
3. **切盘/事件风暴** —— 原来统计全量遍历、监听事件每批都重建完整列表。改为循环内累加统计、`dirty` 标记 + 惰性展平。

索引缓存每 3 秒节流落盘一次，避免频繁写盘。

## 已知限制

- 仅支持 Windows（依赖 Win32 文件系统 API 与 WebView2）。
- 索引缓存写在 exe 同级目录（`index-cache/`），因此**不要安装到 Program Files**，默认安装到 `%LOCALAPPDATA%\Programs\Prism`。
- 权限受限的目录会被跳过，不会提权读取。

## 许可证

[MIT](LICENSE)
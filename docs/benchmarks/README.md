# Windows 打开文件性能

对照 NoteBoard 1.0.5（`c23a549`）与 CPUI 发行候选（`89c5303`）。两组都从 Windows x64 NSIS 安装包提取可执行文件和所需组件。安装包、各二进制与样本的 SHA-256 见[原始数据](windows-open-file.json)。

测试机运行 Windows 11（内部版本 26100），配备 Intel Core i7-11800H，系统识别 31.7 GiB 物理内存，显示缩放 200%，安装 WebView2 158.0.4370.45。测试使用同一台设备及同一显示设置。

## 结果

![稳定版与 CPUI 发行候选的正文可读时间、进程树私有提交和工作集对比](windows-open-file.png)

2026 年 12 月 2 日完成四轮交替启动，共 24 次测量。表中时间与内存为中位数。括号内为正文可读时间的最小值与最大值。每次测量前 250 ms 的系统 CPU 使用率为 19.4% 至 71.2%，逐次数据见[原始数据](windows-open-file.json)。

| 文件 | 版本 | 窗口首现（ms） | 正文首次可读（ms） | 私有提交（MiB） | 工作集（MiB） | 进程总数 / WebView2 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Markdown | 稳定版 | 1,719 | 2,463（2,052–2,811） | 402.5 | 647.2 | 7 / 6 |
| Markdown | CPUI | 486 | 595（518–842） | 10.6 | 41.1 | 1 / 0 |
| JavaScript | 稳定版 | 1,707 | 2,364（2,105–2,618） | 408.2 | 650.5 | 7 / 6 |
| JavaScript | CPUI | 562 | 722（478–832） | 10.6 | 39.6 | 1 / 0 |
| 本地 HTML | 稳定版 | 1,703 | 2,653（2,102–3,333） | 370.0 | 640.2 | 8 / 7 |
| 本地 HTML | CPUI | 487 | 1,800（1,677–2,207） | 198.7 | 422.2 | 7 / 6 |

## 测量方法

- 启动前为每次运行生成独立的漫游目录、本地目录和 WebView2 用户数据目录。两版使用相同的晨光主题、系统字体和预先生成的样本。每次直接从命令行打开一个文件，关闭会话恢复。测试窗口位于单独的 Windows 桌面，客户区设置为 1100 × 720 DIP。
- Markdown 样本包含标题、表格和 80 项观测。JavaScript 样本共 10,000 行，带中文字符串。本地 HTML 样本包含一个标题和一个段落。三份文件均无在线资源，由脚本在运行前生成。
- 在创建进程前开始计时，分别记录主窗口首现和正文首次可读。正文可读时间取第一次成功识别「北风图谱」的截图返回时刻。原生编辑器通过 Windows 窗口截图取样，WebView2 内容通过本地 DevTools 取样。截图处理在计时点之后，采样间隔包含 50 ms 休眠和截图、识别耗时。结果表示采样检测到可读的时间上界。
- 每种文件按稳定版、候选版成对运行，每轮反转两版顺序并轮换文件顺序。每次启动使用新的应用与 WebView2 配置目录。Windows 文件缓存和系统服务保持正常运行。读时和内存均按工作负载取多次运行的中位数。
- 在启动后 6.00、6.25、6.50、6.75、7.00 秒分别遍历主进程及其子进程。每次将进程树内各进程的私有提交和工作集分别求和，再取五次的中位数。相加时可能重复计算跨进程共享的工作集页。原始数据记录实际采样时点、总进程数和 WebView2 进程数。

## 复跑

准备 Windows 11 x64、WebView2、7-Zip、系统简体中文 OCR 语言，以及 Python 3.12。Python 使用 Pillow 11.3、pywin32、psutil 7.0、websockets 15.0 和 Matplotlib 3.9。在构建和其他测试结束后运行。脚本检查已有 NoteBoard 进程，采样结束后仅终止本次启动的测试进程树。

```powershell
python docs/benchmarks/compare-windows.py --stable stable-setup.exe --candidate cpui-setup.exe `
  --stable-revision 'stable-commit-sha' --candidate-revision 'candidate-commit-sha' `
  --rounds 4 --out measurements.json
python docs/benchmarks/plot-windows.py measurements.json comparison.png
```

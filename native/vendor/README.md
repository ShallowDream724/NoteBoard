# CPUI 桌面适配

`Ui::anchor_scroll_y` 按本轮布局中子控件的实际位置调整指定滚动区，使控件顶端保持在给定的视口纵坐标。滚动范围以布局后的内容为准，子控件未挂载时忽略该请求。

Windows 的 `FileDialog::open_folder` 使用 `IFileOpenDialog` 和 `FOS_PICKFOLDERS`，支持地址栏、常用位置和搜索。对话框在独立 STA 线程上运行，只禁用发起选择的窗口。初始目录失效时沿用系统最近位置。取消返回空路径列表，系统调用失败保留错误结果。

搜索式菜单可通过 `Popover::compact()` 使用紧凑间距。菜单项的 `choice` 标记当前选项并在选择后关闭菜单，`shortcuts` 显示对应的快捷键。浮动导航用 `Ui::overlay_intersects` 避开同帧已打开的菜单。

容器通过 `ContextMenu::include_children()` 接收内部控件的右键操作。子控件自带的文本编辑菜单和已声明的右键菜单优先。

底栏路径用 `Popover::open_on_arrows` 支持方向键展开。菜单项和子菜单的 `leading_check` 在图标前预留当前项标记，保留右侧分支箭头。紧凑分支的宽度跟随内容，指针停留 160 毫秒后展开。虚拟列表用 `Submenu::children_with_response` 将焦点交给滚入视口的行，淡出期间通过 `Ui::is_inert` 避免继续发起读取或抢占焦点。

表格行列拖柄、块操作按钮等浮动控件通过 `Container::scroll_through()` 将滚轮和触控板滚动传给指针下的滚动区，同时保留点击和拖动。浮层内的滚动区仍按方向优先接收输入。独立面板和弹出菜单默认隔离滚动，即使上面还叠着拖柄。

嵌入式代码编辑器通过 `Canvas::scroll_delta_y()` 读取分配给画布的纵向位移，再以 `Painter::set_scroll_y()` 上报实际偏移和内容高度。正文滚过代码块时继续滚正文。在可滚动的代码块内开始手势时优先滚代码，到边缘后继续朝外滚动会接回正文。

Windows 精确触控板通过 Direct Manipulation 上报手指移动和系统惯性。`Input::touchpad_pan` 只包含本帧手指直接产生的逻辑像素位移，`touchpad_contact` 在手指停住时仍保持为真，松手或转入惯性时清除。轮播据此在松手时吸附，正文等连续滚动区域仍使用包含惯性的 `scroll_x` 和 `scroll`。其他输入路径的 `touchpad_pan` 为 `None`。

需要自带标题栏和独立滚动区域的模态窗口使用 `Dialog::frame`，由框架继续管理遮罩、焦点、Esc 和无障碍名称。首页和设置等完整挂载的滚动区使用 `focus_offscreen`，让 Tab 可到达视口外的操作并把它滚入可见范围。

菜单触发器用 `menu_chevron`，自绘按钮通过 `menu_turn` 和 `Painter::menu_arrow` 共用开启状态与旋转进度。改变方向时从当前角度继续。嵌入式编辑器借助 `decorate_input` 按 UTF-8 字节范围绘制前景和括号背景。输入法组合、选区和光标仍归文本控件管理。自动增高的多行输入按本帧高度限制滚动位置。

自绘编辑区用 `Painter::caret_shown` 复用框架的输入计时，关闭动效时保持光标可见。定位提示用 `Ui::visible_ime_rect` 取得同一焦点控件上一次布局后仍在视口内的插入位置。提示层只绘制，既不请求焦点也不接收鼠标。

自绘编辑区通过 `Ui::press_count` 在按下时取得连续点击次数，使双击后的拖选从词边界开始。原生输入框和自绘编辑区共用 `cpui::words::at` 的离线分词。正文与源码通过 `cpui::line_breaks` 使用框架的 Unicode 断行规则，返回值均为 UTF-8 字节位置。普通折行与超长词的应急断行通过 `cpui::allows_line_break` 共用中文行首行尾禁则。

窗口在快捷键分发之前识别左右 Ctrl 的独立按下和松开，触发单帧事件 `Input::control_released_alone`。Windows 在每次真正按下 Ctrl 时读取当前窗口线程的按键状态。按住期间可滚动，组合键、鼠标点击、实际组字和失焦会取消本次手势。忽略合成按键、迟到的无关松键和空预编辑，避免一次漏收松键持续阻塞后续定位。

窗口将平台自动重复标记随编辑键一起传递，按键延后处理或随焦点重放时也会保留。需要按一次确认的操作可用 `Input::has_fresh_key_press` 判断本轮输入是否包含一次新的按下。模拟输入可用 `Input::push_key_event` 指定重复标记。

正文通过 `Ui::grapheme_advances` 在完整文本中测量字素位置。部分选中的文字用 `Painter::text_clipped_x` 在原文上分区着色，保持标点挤压和字形组合。`Painter::fill_path_overhanging` 只扩大指定路径的横向绘制范围，重绘区域包含超出的部分，父级裁切与命中区域保持原样。

扫描字体文件时，`FontFamily::aliases` 收集最接近常规字重的字体族名、全名和 PostScript 名。选择器通过 `FontFamily::name_key` 和 `FontFamily::lookup` 复用渲染器的名称索引。标准族名优先，其次是唯一的本地化别名，再其次是英文前缀后完整且唯一的中文短名。重名时保留候选供用户选择。目录和索引在进程内各初始化一次。

Windows 在最后一次布局后、绘制前调用 `App::sync_native_overlays`。它按窗口提供浮层面板的位置、圆角和当前比例，包含无交互的悬停提示。通知的透明全窗容器只上报内部卡片。浮层全部消失时仍需传空迭代器，让宿主恢复子窗口区域。

图标笔画按图标边长等比缩放，但不细于 1.5 逻辑像素（`ui/icon.rs` 的 `THINNEST_STROKE`）。笔画对齐到整像素后，原比例在 15 px 时只有 1.25 px，和同字号文字放在一起显得发灰。18 px 及以上的图标不受影响，图标位置缓存同时以线宽为键。

滑块轨道 4 逻辑像素（`ui/slider.rs` 的 `SLIDER_TRACK`），进度条保持 6。拖拽钮是带细描边和两层柔和投影的浅色圆钮，深色主题取前景与背景的混合色；悬停时半径加 0.5，聚焦时外圈加强调色光环。原样式是实心强调色圆点，和同色的已填充轨道连成一片。

文本输入和按钮通过 `.font(FontKind)` 选择字体族，默认 `Ui`，`TextInput::mono()` 等同于 `.font(FontKind::Mono)`。笔记里的折叠块和提示块标题用 `FontKind::Custom(0)` 跟随正文字体。输入框的换行缓存以字体族、字重和文本修订号为键。

Windows 窗口由框架统一登记 OLE 拖放。`Ui::drop_hover` 提供格式、落点、修饰键和右键拖动状态。`Ui::drop_hover_names` 列出路径和虚拟文件名，`Ui::drop_hover_paths` 只提供来自 CF_HDROP 的磁盘路径。每帧用 `Ui::set_drop_effect` 选择复制、移动、链接或拒绝，默认复制，受拖动源允许的操作限制。松手时从 `Ui::dropped_info` 读取最终落点和按键。`Ui::dropped_data` 与 `Ui::clipboard_data` 可同时取得文件路径、虚拟文件、PNG 图片、HTML 片段及来源网址、链接和纯文本。位图转换为 PNG，单个虚拟文件或图片限 32 MiB，一次合计最多 64 MiB。

框架、渲染器与图标使用 [CPUI 0.3.0 之后的同一份快照](https://github.com/DEEIX-AI/cpui/commit/39fdfe8ddd05b12c5b149a082a6388a0e3002e99)，通过工作区路径依赖锁定。

升级时还需核对系统文件选择器的取消结果、窗口字体切换和测量、画布共享位图和局部模糊、输入组件和按钮的字重与字体族、自定义窗口按钮、画布焦点指示、分隔线的显示宽度与拖拽范围、图标最小线宽、滑块轨道与拖拽钮，以及 Windows 拖放预览、操作反馈和剪贴板多格式读取。上游已支持的部分可切回。发布包从实际依赖图收集 LICENSE 和 NOTICE。

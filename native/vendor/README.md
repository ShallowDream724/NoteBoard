# CPUI 桌面适配

搜索式菜单可通过 `Popover::compact()` 使用紧凑间距。菜单项的 `choice` 标记当前选项并在选择后关闭菜单，`shortcuts` 显示对应的快捷键。浮动导航用 `Ui::overlay_intersects` 避开同帧已打开的菜单。

容器通过 `ContextMenu::include_children()` 接收内部控件的右键操作。子控件自带的文本编辑菜单和已声明的右键菜单优先。

表格行列拖柄、块操作按钮等浮动控件通过 `Container::scroll_through()` 将滚轮和触控板滚动传给指针下的滚动区，同时保留点击和拖动。浮层内的滚动区仍按方向优先接收输入。独立面板和弹出菜单默认隔离滚动，即使上面还叠着拖柄。

嵌入式代码编辑器通过 `Canvas::scroll_delta_y()` 读取分配给画布的纵向位移，再以 `Painter::set_scroll_y()` 上报实际偏移和内容高度。正文滚过代码块时继续滚正文。在可滚动的代码块内开始手势时优先滚代码，到边缘后继续朝外滚动会接回正文。

Windows 精确触控板通过 Direct Manipulation 上报手指移动和系统惯性。`Input::touchpad_pan` 只包含本帧手指直接产生的逻辑像素位移，`touchpad_contact` 在手指停住时仍保持为真，松手或转入惯性时清除。轮播据此在松手时吸附，正文等连续滚动区域仍使用包含惯性的 `scroll_x` 和 `scroll`。其他输入路径的 `touchpad_pan` 为 `None`。

需要自带标题栏和独立滚动区域的模态窗口使用 `Dialog::frame`，由框架继续管理遮罩、焦点、Esc 和无障碍名称。首页和设置等完整挂载的滚动区使用 `focus_offscreen`，让 Tab 可到达视口外的操作并把它滚入可见范围。

菜单触发器用 `menu_chevron`，自绘按钮通过 `menu_turn` 和 `Painter::menu_arrow` 共用开启状态与旋转进度。改变方向时从当前角度继续。嵌入式编辑器借助 `decorate_input` 按 UTF-8 字节范围绘制前景和括号背景。输入法组合、选区和光标仍归文本控件管理。自动增高的多行输入按本帧高度限制滚动位置。

自绘编辑区用 `Painter::caret_blink_phase` 区分闪烁暗相和窗口失焦，复用框架的输入计时。定位提示用 `Ui::visible_ime_rect` 取得同一焦点控件上一次布局后仍在视口内的插入位置。提示层只绘制，既不请求焦点也不接收鼠标。

框架、渲染器与图标使用 [CPUI 0.3.0 之后的同一份快照](https://github.com/DEEIX-AI/cpui/commit/39fdfe8ddd05b12c5b149a082a6388a0e3002e99)，通过工作区路径依赖锁定。

升级时还需核对系统文件选择器的取消结果、窗口字体切换和测量、画布共享位图和局部模糊、输入组件字重、自定义窗口按钮、画布焦点指示及分隔线的显示宽度与拖拽范围。上游已支持的部分可切回。发布包从实际依赖图收集 LICENSE 和 NOTICE。

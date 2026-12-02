"""Render the Windows comparison figure from a captured measurement JSON file."""
import argparse
import json
from pathlib import Path
from statistics import median

import matplotlib
matplotlib.use('Agg')
import matplotlib.pyplot as plt
from matplotlib.patches import Patch
from matplotlib.ticker import MaxNLocator


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument('input', type=Path)
    cli.add_argument('output', type=Path)
    options = cli.parse_args()
    data = json.loads(options.input.read_text(encoding='utf-8'))
    samples = data['samples']
    workloads = [('md', 'Markdown 笔记'), ('js', 'JavaScript 源码'), ('html', '本地 HTML 预览')]
    metrics = [('readable_ms', '正文首次可读', 'ms'),
               ('private_mib', '进程树私有提交', 'MiB'),
               ('working_set_mib', '进程树工作集', 'MiB')]
    labels = {'stable': 'NoteBoard 1.0.5', 'candidate': 'CPUI 发行候选'}
    colors = {'stable': '#767F93', 'candidate': '#1264CD'}
    count = len({row['trial'] for row in samples})
    if count < 3 or any(sum(row['file'] == suffix and row['edition'] == role for row in samples) != count
                        for suffix, _ in workloads for role in labels):
        raise SystemExit('The comparison requires at least three balanced trials for every workload and edition.')

    plt.rcParams.update({
        'font.family': ['Microsoft YaHei', 'DejaVu Sans'],
        'font.size': 12, 'axes.edgecolor': '#C9D2DD', 'axes.labelcolor': '#455166',
        'text.color': '#182536', 'xtick.color': '#4F5E70', 'ytick.color': '#182536',
        'figure.facecolor': '#FFFFFF', 'axes.facecolor': '#FFFFFF',
    })
    fig, axes = plt.subplots(1, len(metrics), figsize=(13.1, 5.25), sharey=True)
    fig.subplots_adjust(left=.155, right=.98, top=.68, bottom=.18, wspace=.24)
    fig.text(.044, .92, '同机打开文件性能对照', fontsize=22, weight='bold')
    windows = 'Windows 11' if int(data['hardware']['os_version'].split('.')[2]) >= 22000 else 'Windows 10'
    fig.text(.044, .854, f'{windows}  ·  发行构建  ·  每版每类 {count} 次交替启动，取中位数',
             color='#526176', fontsize=11)
    fig.legend([Patch(color=colors[r]) for r in labels], list(labels.values()), ncols=2,
               loc='upper left', bbox_to_anchor=(.035, .825), frameon=False, fontsize=10.5)
    for axis, (key, heading, unit) in zip(axes, metrics):
        maximum = max(row[key] for row in samples)
        for index, (suffix, _) in enumerate(workloads):
            for offset, role in zip((-.16, .16), labels):
                center = index + offset
                values = [row[key] for row in samples if row['edition'] == role and row['file'] == suffix]
                value = median(values)
                axis.barh(center, value, height=.23, color=colors[role], zorder=3)
                axis.text(max(value + maximum * .025, maximum * .032), center, f'{int(value + .5):,}',
                          va='center', ha='left', fontsize=10, color=colors[role], weight='bold')
        axis.set(xlim=(0, maximum * 1.22), ylim=(2.5, -.5))
        axis.set_title(heading + f'（{unit}）', loc='left', weight='bold', pad=13, fontsize=11.5)
        axis.set_yticks(range(len(workloads)), [label for _, label in workloads])
        axis.xaxis.set_major_locator(MaxNLocator(nbins=4, integer=True))
        axis.grid(axis='x', color='#E4EAF1', lw=.8, zorder=0)
        axis.spines[['top', 'right', 'left']].set_visible(False)
        axis.tick_params(axis='both', length=0, pad=8, labelsize=10)
    fig.text(.044, .048, '可读时间由首个识别到正文标记的窗口截图确定。内存采样在启动后 6–7 秒。',
             fontsize=9.5, color='#526176')
    fig.savefig(options.output, dpi=160)


if __name__ == '__main__':
    main()

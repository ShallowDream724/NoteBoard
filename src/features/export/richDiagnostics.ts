import type { RichExportSummary } from './richProjection';

export function richExportDiagnostics(summary: RichExportSummary | undefined, target: string): string[] {
  if (!summary || target === 'noteboard') return [];
  const result: string[] = [];
  const portable = ['md', 'docx', 'latex'].includes(target);
  if (portable && summary.grids) result.push(`${summary.grids} 组图片拼图已保留为完整网格，包含全部图片、图注与空槽。`);
  if (target !== 'html5' && summary.carousels) result.push(`${summary.carousels} 组图片轮播已展开为完整网格。`);
  if (target !== 'html5' && summary.disclosures) result.push(`${summary.disclosures} 个折叠块已展开，标题与正文完整保留。`);
  if (target !== 'html5' && summary.concealed) result.push(`${summary.concealed} 处模糊效果已移除，内容完整保留。`);
  if (summary.annotations && target !== 'html5') result.push(`${summary.annotations} 处补充说明已${['docx', 'latex'].includes(target) ? '转换为脚注' : '编号并附于文末'}。`);
  if (summary.recovered) result.push(`${summary.recovered} 处无法解析的内容已按原文保留为代码块。`);
  return result;
}

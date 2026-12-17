import type { JSONContent } from '@tiptap/core';

export function withoutAnnotations(node: JSONContent): JSONContent {
  const { attrs, marks, content, ...rest } = node;
  const cleanAttrs = attrs && { ...attrs };
  if (cleanAttrs) delete cleanAttrs.annotationId;
  return {
    ...rest,
    ...(cleanAttrs ? { attrs: cleanAttrs } : {}),
    ...(marks ? { marks: marks.filter(mark => mark.type !== 'annotationReference') } : {}),
    ...(content ? { content: content
      .filter(child => child.type !== 'annotationStore' && child.type !== 'annotationBody')
      .map(withoutAnnotations) } : {}),
  };
}

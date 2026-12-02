import templates from './infographicTemplates.json';

export type InfographicTemplate = (typeof templates)[number];

export const INFOGRAPHIC_TEMPLATES: InfographicTemplate[] = templates;

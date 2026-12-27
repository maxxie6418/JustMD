export interface EditContext {
  text: string;
  canFormat: boolean;
  canCut: boolean;
  rect: DOMRect | undefined;
  valid(): boolean;
  restore(): void;
  replace(text: string, select?: boolean): void;
  selectAll(): void;
}

export interface SlashContext {
  key: string;
  query: string;
  rect: DOMRect;
  remove(): void;
}

export const slashPattern = /^\s*[/／、]([^\n]*)$/u;

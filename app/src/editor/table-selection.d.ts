export type CellChange = { row: number; column: number; value: string };
export type TablePaste = { table: HTMLTableElement; changes: CellChange[] };

declare global {
  var bindJustMDTableSelection: (root: HTMLElement, tableSelector: string, options: {
    canPaste: () => boolean;
    paste: (targets: TablePaste[]) => void;
    readCell: (cell: HTMLTableCellElement) => string;
  }) => { clear: () => void };
}

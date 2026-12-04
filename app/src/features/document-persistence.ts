import { saveDocument, submitEdits, type DocumentInfo, type DocumentStatus, type TextEdit } from "../bridge/documents";

type DocumentVersion = Pick<DocumentInfo, "id" | "version">;

export class DocumentPersistence {
  private readonly pending: TextEdit[][] = [];
  private readonly failedVersions = new Map<number, number>();
  private queuedDocument: DocumentInfo | undefined;
  private committing: Promise<boolean> | undefined;
  private saveFlight: Promise<Awaited<ReturnType<typeof saveDocument>>> | undefined;
  private savingId: number | undefined;
  private editFailed = false;

  constructor(
    private readonly applyStatus: (doc: DocumentInfo, status: DocumentStatus) => void,
    private readonly changed: () => void,
    private readonly reportError: (error: unknown) => void,
  ) {}

  get hasPending(): boolean { return this.pending.length > 0; }
  get isSaving(): boolean { return this.savingId !== undefined; }

  isDirty(doc: DocumentInfo): boolean {
    return this.queuedDocument === doc && this.hasPending || doc.version !== doc.status.savedVersion;
  }

  canAutoSave(doc: DocumentInfo): boolean {
    return this.isDirty(doc) && !doc.status.conflict && !this.hasEditFailure(doc) && !this.hasSaveFailure(doc);
  }

  hasEditFailure(doc: DocumentInfo): boolean { return this.queuedDocument === doc && this.editFailed; }
  hasSaveFailure(doc: DocumentVersion): boolean { return this.failedVersions.get(doc.id) === doc.version; }
  isSavingDocument(id: number): boolean { return this.savingId === id; }
  forget(id: number): void { this.failedVersions.delete(id); }

  enqueue(doc: DocumentInfo, edits: TextEdit[]): void {
    this.queuedDocument = doc;
    this.pending.push(edits);
    this.editFailed = false;
    this.changed();
    void this.flush();
  }

  flush(): Promise<boolean> {
    if (!this.queuedDocument || !this.hasPending) return Promise.resolve(true);
    this.committing ??= this.commit(this.queuedDocument).finally(() => { this.committing = undefined; });
    return this.committing;
  }

  private async commit(doc: DocumentInfo): Promise<boolean> {
    try {
      while (this.pending.length) {
        const status = await submitEdits(doc, this.pending[0]);
        this.pending.shift();
        this.editFailed = false;
        this.applyStatus(doc, status);
      }
      this.queuedDocument = undefined;
      return true;
    } catch (error) {
      this.editFailed = true;
      this.changed();
      this.reportError(error);
      return false;
    }
  }

  async waitForSave(): Promise<void> {
    await this.saveFlight?.catch(() => undefined);
  }

  async save(doc: DocumentVersion, options: { background?: boolean; overwrite?: number } = {}) {
    while (this.saveFlight) await this.waitForSave();
    const { id, version } = doc;
    const task = saveDocument({ id, version }, options.overwrite, options.background);
    this.saveFlight = task;
    this.savingId = id;
    this.changed();
    try {
      const result = await task;
      this.failedVersions.delete(id);
      return result;
    } catch (error) {
      this.failedVersions.set(id, version);
      throw error;
    } finally {
      this.saveFlight = undefined;
      this.savingId = undefined;
      this.changed();
    }
  }
}

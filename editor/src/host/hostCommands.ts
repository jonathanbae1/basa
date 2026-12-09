import type { PageId } from '../core/model';
import type { HostContext } from './hostContext';
import type { Command, EditorHost, Result } from './EditorHost';
import { newPageId } from './files';
import { beginBatch, noteRevisions, revisionOf, settleBatch } from './mirror';
import { toast } from './ui';
import { refusePropertyBatch } from './workspace';

let lastBatchId: string | null = null;
export function takeCommandBatchId(): string | null {
  const id = lastBatchId;
  lastBatchId = null;
  return id;
}

function isRevisions(value: unknown): value is Record<PageId, string> {
  return typeof value === 'object' && value !== null && Object.values(value).every((item) => typeof item === 'string');
}

export class HostCommands {
  private readonly pending = new Map<string, (result: Result<void>) => void>();

  constructor(private readonly ctx: HostContext) {
    ctx.dispatch.register('commandResult', (message) => this.commandResult(message));
  }

  createPage(options: Parameters<EditorHost['createPage']>[0]): PageId | null {
    const id = newPageId();
    const result = this.execute([{ type: 'page.create', id, ...options, now: Date.now() }]);
    if (!result.ok) {
      toast(result.error, { tone: 'error' });
      return null;
    }
    return id;
  }

  execute(commands: Command[]): Result<void> {
    return this.send(commands);
  }

  executeAcknowledged(commands: Command[]): Promise<Result<void>> {
    return new Promise((resolve) => {
      const result = this.send(commands, resolve);
      if (!result.ok) resolve(result);
    });
  }

  private send(commands: Command[], resolve?: (result: Result<void>) => void): Result<void> {
    lastBatchId = null;
    const commandId = crypto.randomUUID();
    const bases: Record<PageId, string | null> = {};
    for (const command of commands) if ('id' in command) bases[command.id] = revisionOf(command.id);
    const result = beginBatch(commandId, commands);
    if (!result.ok) return result;
    lastBatchId = commandId;
    if (resolve) this.pending.set(commandId, resolve);
    this.ctx.transport.post({ type: 'execute', commandId, commands, bases });
    return { ok: true, value: undefined };
  }

  commandResult(message: { type: string } & Record<string, unknown>): void {
    if (typeof message.commandId !== 'string' || typeof message.ok !== 'boolean')
      throw new Error('commandResult needs commandId and ok');
    settleBatch(message.commandId, message.ok);
    // the next batch, such as an undo, must build on what this one wrote; the mirror behind this result comes later
    if (isRevisions(message.revisions)) noteRevisions(message.revisions);
    const resolve = this.pending.get(message.commandId);
    this.pending.delete(message.commandId);
    resolve?.(message.ok ? { ok: true, value: undefined } : {
      ok: false, error: typeof message.error === 'string' ? message.error : 'Command was refused',
    });
    if (!message.ok) {
      refusePropertyBatch(message.commandId);
      toast(typeof message.error === 'string' ? message.error : 'Command was refused', { tone: 'error' });
    }
  }
}

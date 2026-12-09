export type HostHandler = (message: { type: string } & Record<string, unknown>) => unknown;

export class Dispatch {
  private readonly handlers = new Map<string, HostHandler>();
  constructor(private readonly unknown: (type: string) => void) {}
  register(type: string, handler: HostHandler): void { this.handlers.set(type, handler); }
  dispatch(message: { type: string } & Record<string, unknown>): unknown {
    const handler = this.handlers.get(message.type);
    return handler ? handler(message) : this.unknown(message.type);
  }
}

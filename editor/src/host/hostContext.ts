// What every host module of BridgeHost is built with: the transport to the shell, the
// dispatch registry for host messages it answers (a module registers its handlers in its constructor),
// logging, and a toast tap the debug surface reads. One object, built once by EditorBridge.
import type { Dispatch } from '../bridge/dispatch';

export interface Transport {
  post(message: Record<string, unknown>): void;
  request(message: Record<string, unknown>): Promise<unknown>;
}

export interface HostContext {
  readonly transport: Transport;
  readonly dispatch: Dispatch;
  log(level: 'info' | 'warn' | 'error', text: string): void;
  // every toast shown, for the debug surface
  readonly toastTaps: Set<(message: string) => void>;
}

export function hostContext(transport: Transport, dispatch: Dispatch): HostContext {
  const log = (level: 'info' | 'warn' | 'error', text: string) => transport.post({ type: 'log', level, text });
  return {
    transport,
    dispatch,
    log,
    toastTaps: new Set(),
  };
}

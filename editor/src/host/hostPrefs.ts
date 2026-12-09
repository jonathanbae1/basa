import { DEFAULT_PREFERENCES } from './preferences';
import type { Preferences } from './preferences';
import type { HostContext } from './hostContext';

export class HostPrefs {
  private preferences: Preferences = DEFAULT_PREFERENCES;
  private readonly preferenceListeners = new Set<() => void>();
  private pendingPreferences: Partial<Preferences> | null = {};
  private readonly propertyTypesLoad: Promise<Record<string, string>>;
  private propertyTypes: Record<string, string> = {};

  constructor(private readonly ctx: HostContext) {
    void this.ctx.transport.request({ type: 'preferences', operation: 'get' }).then((value) => {
      this.preferences = { ...DEFAULT_PREFERENCES, ...(value as Preferences), ...this.pendingPreferences };
      this.pendingPreferences = null;
      for (const listener of this.preferenceListeners) listener();
    }, (error) => {
      this.pendingPreferences = null;
      console.error('Failed to load preferences', error);
    });
    this.propertyTypesLoad = this.ctx.transport.request({ type: 'propertyTypes', operation: 'read' }).then((value) => {
      this.propertyTypes = value as Record<string, string>;
      return this.propertyTypes;
    });
    void this.propertyTypesLoad.catch((error) => console.error('Failed to load property types', error));
    ctx.dispatch.register('preferencesChanged', (message) => this.replacePreferences(message.values));
  }

  getPreferences(): Preferences {
    return this.preferences;
  }

  setPreferences(patch: Partial<Preferences>): void {
    this.preferences = { ...this.preferences, ...patch };
    if (this.pendingPreferences) Object.assign(this.pendingPreferences, patch);
    for (const listener of this.preferenceListeners) listener();
    void this.ctx.transport.request({ type: 'preferences', operation: 'set', patch }).catch((error) => {
      console.error('Failed to save preferences', error);
    });
  }

  // The shell pushes the whole set after its Settings window changed a value. A load still in flight must not
  // overwrite it, so the values count as edits made during loading.
  private replacePreferences(values: unknown): void {
    if (typeof values !== 'object' || values === null || Array.isArray(values))
      throw new Error('preferencesChanged needs the values of the preferences');
    this.preferences = { ...DEFAULT_PREFERENCES, ...(values as Preferences) };
    if (this.pendingPreferences) this.pendingPreferences = { ...(values as Preferences) };
    for (const listener of this.preferenceListeners) listener();
  }

  subscribePreferences(listener: () => void): () => void {
    this.preferenceListeners.add(listener);
    return () => this.preferenceListeners.delete(listener);
  }

  async readPropertyTypes(): Promise<Record<string, string>> {
    await this.propertyTypesLoad;
    return this.propertyTypes;
  }

  async writePropertyTypes(types: Record<string, string>): Promise<void> {
    await this.propertyTypesLoad;
    this.propertyTypes = { ...types };
    await this.ctx.transport.request({ type: 'propertyTypes', operation: 'write', types: this.propertyTypes });
  }
}

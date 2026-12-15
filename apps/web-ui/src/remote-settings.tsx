import { useEffect, useRef, useState } from 'react';
import type { ServerApi } from './server-api';
import type { RemoteBridge, RemoteStatus } from './remote-control';
import { Button } from './ui';

export function RemoteSettings({ api, remote, grant, profile }: { api: ServerApi; remote: RemoteBridge; grant: string; profile: number }) {
  const [status, setStatus] = useState<RemoteStatus>({ enabled: false });
  const [available, setAvailable] = useState<boolean>();
  const [name, setName] = useState('Living Room');
  const [boot, setBoot] = useState(false);
  const [busy, setBusy] = useState(false);
  const operation = useRef(false);
  const [error, setError] = useState('');
  useEffect(() => {
    let alive = true;
    const update = (s: RemoteStatus) => { if (alive) { setStatus(s); if (s.enabled) setBoot(!!s.boot); } };
    const stop = remote.subscribe(event => { if (event.remoteStatus) update(event.remoteStatus); });
    void remote.status().then(s => { update(s); if (alive && s.name) setName(s.name); }).catch(() => {});
    void api.capabilities().then(c => { if (alive) setAvailable(c.remote_control === true); }).catch(() => { if (alive) setAvailable(false); });
    return () => { alive = false; stop(); };
  }, [api, remote]);
  const run = async (fn: () => Promise<RemoteStatus>) => {
    if (operation.current) return;
    operation.current = true; setBusy(true); setError('');
    try { const s = await fn(); setStatus(s); if (s.enabled) setBoot(!!s.boot); if (s.name) setName(s.name); }
    catch (e) {
      setError(e instanceof Error ? e.message : 'Remote operation failed');
      // Failure can still mean local credentials were erased (e.g. uncertain rotation).
      try { setStatus(await remote.status()); } catch { /* retain last known status */ }
    }
    finally { operation.current = false; setBusy(false); }
  };
  const blocked = busy || !!status.revoking;
  const pending = status.pendingRevocations ?? (status.pendingRevocation ? [status.pendingRevocation] : []);
  return <div className="list-page remote-settings" aria-busy={busy}>
    <header className="management-heading"><div><h2>Remote control</h2><p className="muted">Allow authorized assistants to play media on this TV.</p></div></header>
    <div className="account-box remote-summary">
      <div className="remote-summary-copy"><h3>{status.enabled ? 'Remote control is on' : 'Remote control is off'}</h3>
        <p className={`remote-connection ${status.connected ? 'connected' : ''}`} role="status"><span aria-hidden="true" />{status.revoking ? 'Removing device access…' : status.connected ? 'Connected to server' : status.enabled ? 'Waiting for connection' : 'Not connected'}</p>
        <small className="muted">When enabled, Android shows a notification while this TV is available.</small></div>
      <Button data-focus-id="remote-toggle" primary={!status.enabled} aria-disabled={blocked || (!status.enabled && (available !== true || !name.trim()))}
        onClick={() => void run(() => status.enabled ? remote.disable() : remote.enable(grant, profile, name.trim(), boot))}>{status.enabled ? 'Disable' : 'Enable remote control'}</Button>
    </div>
    {available === false && <p className="footnote remote-notice">Remote control is not enabled on the server. A trusted HTTPS connection is required.</p>}
    <section className="remote-options" aria-label="Remote control settings">
    <div className="setting-row remote-setting-row remote-name-row"><div className="remote-row-copy"><h3 className="remote-row-title">TV name</h3><p className="remote-row-description">This name helps you choose the right TV.</p></div>
      <div className="remote-name-controls"><label className="remote-name-field"><span>DISPLAY NAME</span><input className="remote-name-input" aria-label="TV name" maxLength={128} value={name} readOnly={blocked} onChange={e => setName(e.target.value)} /></label>
        <Button data-focus-id="remote-name" aria-disabled={blocked || !status.enabled || !name.trim()} onClick={() => void run(() => remote.rename(name.trim()))}>Save name</Button></div></div>
    <div className="setting-row remote-setting-row"><div className="remote-row-copy"><h3 className="remote-row-title">Background launch</h3><p className="remote-row-description">{status.backgroundLaunch ? 'Allowed to open Media Hub for a play request.' : 'Allow this TV to open Media Hub for a play request.'}</p></div>
      <Button data-focus-id="remote-permission" aria-disabled={blocked} onClick={() => void run(async () => { await remote.permission(); return remote.status(); })}>Open permission settings</Button></div>
    <div className="setting-row remote-setting-row"><div className="remote-row-copy"><h3 className="remote-row-title">Start after reboot</h3><p className="remote-row-description">Optional. Availability depends on Android and TV firmware.</p></div>
      <Button data-focus-id="remote-boot" aria-disabled={blocked} aria-pressed={boot} onClick={() => { const next = !boot; if (status.enabled) void run(() => remote.boot(next)); else setBoot(next); }}>{boot ? 'On' : 'Off'}</Button></div>
    <div className="setting-row remote-setting-row"><div className="remote-row-copy"><h3 className="remote-row-title">Device security</h3><p className="remote-row-description">Replace this TV’s private access credential.</p></div>
      <Button data-focus-id="remote-rotate" aria-disabled={blocked || !status.enabled} onClick={() => void run(() => remote.rotate())}>Rotate credential</Button></div>
    </section>
    {(error || status.error) && <p role="alert">{error || status.error}</p>}
    {pending.length > 0 && <div className="footnote remote-revocation" role="alert"><strong>Server hasn’t confirmed removal of {pending.length} device credential{pending.length === 1 ? '' : 's'}.</strong>
      <div className="remote-revocation-actions"><span>Ask the administrator to revoke device access.</span>
        <details><summary>Show device IDs</summary><ul>{pending.map(id => <li key={id}><code>{id}</code></li>)}</ul></details>
      </div>
    </div>}
    <p className="footnote remote-notice">An administrator must grant each assistant access to this TV and profile. Parental controls remain locked for remote requests.</p>
  </div>;
}

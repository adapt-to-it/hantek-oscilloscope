<script lang="ts">
  // Collegamento a un 6022BE in rete: host, porta, token e copia sul dispositivo. Precompila con l'ultimo indirizzo usato.
  import { connectRemote } from '../api'
  import { tr } from '../i18n/msg/shell'
  import { loadTarget, parseTarget, saveTarget } from './remote'

  interface Props {
    onclose: () => void
  }

  let { onclose }: Props = $props()

  const saved = loadTarget()
  let host = $state(saved.host)
  let port = $state(String(saved.port))
  let token = $state(saved.token)
  let keepCopy = $state(saved.keepCopy)
  let pending = $state(false)
  let error = $state<string | null>(null)

  async function connect(event: SubmitEvent) {
    event.preventDefault()
    if (pending) return
    error = null
    const result = parseTarget(host, port, token)
    if (!result.ok) {
      error = tr(result.error)
      return
    }
    pending = true
    try {
      await connectRemote({ ...result.target, keepCopy })
      saveTarget({ host: result.target.host, port: result.target.port, token: result.target.token ?? '', keepCopy })
      onclose()
    } catch (err) {
      error = String(err)
    } finally {
      pending = false
    }
  }

  const inputStyle = 'height:34px;padding:0 10px;border-radius:8px;background:#12151a;border:1px solid #2a313b;color:#e8ebef;font:inherit;font-size:14px'
</script>

<svelte:window onkeydown={(event) => { if (event.key === 'Escape') onclose() }} />

<div
  role="presentation"
  onclick={(event) => { if (event.target === event.currentTarget) onclose() }}
  style="position:fixed;inset:0;z-index:60;background:#05070ad9;display:flex;align-items:center;justify-content:center;padding:20px"
>
  <div class="card" role="dialog" aria-modal="true" aria-label={tr('remoteModalTitle')} style="width:min(440px,100%);max-height:100%;overflow:auto;display:flex;flex-direction:column;gap:14px;padding:16px 18px;background:#0e1115;border-color:#3a4350;box-shadow:0 20px 60px #000c">
    <div style="display:flex;align-items:flex-start;gap:12px">
      <h2 style="flex:1;font-size:18px;font-weight:700">{tr('remoteModalTitle')}</h2>
      <button class="btn" type="button" onclick={onclose} aria-label={tr('close')} style="height:34px;padding:0 10px">
        <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M2 2l10 10M12 2 2 12"></path></svg>
        <span class="kbd">Esc</span>
      </button>
    </div>

    <form onsubmit={connect} style="display:flex;flex-direction:column;gap:12px">
      <label style="display:flex;flex-direction:column;gap:6px;font-size:13px;color:#9aa3af">
        {tr('remoteHost')}
        <input type="text" bind:value={host} autocomplete="off" spellcheck="false" style="{inputStyle};font-family:var(--mono, monospace)" />
      </label>
      <label style="display:flex;flex-direction:column;gap:6px;font-size:13px;color:#9aa3af">
        {tr('remotePort')}
        <input type="text" inputmode="numeric" bind:value={port} autocomplete="off" style={inputStyle} />
      </label>
      <label style="display:flex;flex-direction:column;gap:6px;font-size:13px;color:#9aa3af">
        {tr('remoteToken')}
        <input type="password" bind:value={token} autocomplete="off" style={inputStyle} />
      </label>
      <label style="display:flex;align-items:center;gap:8px;font-size:13px;color:#c3cad4">
        <input type="checkbox" bind:checked={keepCopy} />
        {tr('remoteKeepCopy')}
      </label>

      {#if error}
        <div role="alert" style="font-size:13px;line-height:1.45;color:#ff7a6b;text-wrap:pretty">{error}</div>
      {/if}

      <div style="display:flex;justify-content:flex-end;gap:8px">
        <button class="btn" type="button" onclick={onclose}>{tr('cancel')}</button>
        <button class="btn run" type="submit" disabled={pending}>
          {pending ? tr('remoteConnecting') : tr('remoteConnect')}
        </button>
      </div>
    </form>
  </div>
</div>

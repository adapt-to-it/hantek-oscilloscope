<script lang="ts">
  // Schermata di collegamento, mostrata quando non c'è una sorgente. Stessa logica del modulo RemoteModal, senza chiusura.
  import { connectRemote, retryDevice, useSimulator } from '../api'
  import { tr as trShell } from '../i18n/msg/shell'
  import { tr } from '../i18n/msg/mobile'
  import { loadTarget, parseTarget, saveTarget } from '../shell/remote'
  import type { ConnectScreenProps } from './types'

  let { error: externalError = null }: ConnectScreenProps = $props()

  const saved = loadTarget()
  let host = $state(saved.host)
  let port = $state(String(saved.port))
  let token = $state(saved.token)
  let keepCopy = $state(saved.keepCopy)
  let pending = $state(false)
  let formError = $state<string | null>(null)
  const shownError = $derived(formError ?? externalError)

  async function connect(event: SubmitEvent) {
    event.preventDefault()
    if (pending) return
    formError = null
    const result = parseTarget(host, port, token)
    if (!result.ok) {
      formError = trShell(result.error)
      return
    }
    pending = true
    try {
      await connectRemote({ ...result.target, keepCopy })
      saveTarget({ host: result.target.host, port: result.target.port, token: result.target.token ?? '', keepCopy })
    } catch (err) {
      formError = String(err)
    } finally {
      pending = false
    }
  }

  // Simulatore o Hantek sulla porta USB del telefono (OTG): Android chiede il permesso per il dispositivo,
  // e di nuovo dopo il caricamento del firmware, quando l'Hantek si ripresenta con un altro VID.
  async function useLocal(open: () => Promise<void>) {
    if (pending) return
    formError = null
    pending = true
    try {
      await open()
    } catch (err) {
      formError = String(err)
    } finally {
      pending = false
    }
  }
</script>

<section class="connect">
  <div class="brand">
    <div class="logo" aria-hidden="true">
      <svg width="30" height="30" viewBox="0 0 30 30" fill="none"><path d="M2 15h5l3-9 5 18 4-14 3 5h6" stroke="#3fd68a" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/></svg>
    </div>
    <h2>{tr('connectTitle')}</h2>
    <p>{tr('connectIntro')}</p>
    <p class="cmd">h6022 serve --lan</p>
  </div>

  <div class="form">
    <form onsubmit={connect}>
      <div class="two">
        <div class="field">
          <label for="connect-host">{trShell('remoteHost')}</label>
          <input id="connect-host" type="text" bind:value={host} autocomplete="off" spellcheck="false" />
        </div>
        <div class="field">
          <label for="connect-port">{trShell('remotePort')}</label>
          <input id="connect-port" type="text" inputmode="numeric" bind:value={port} autocomplete="off" />
        </div>
      </div>
      <div class="field">
        <label for="connect-token">{trShell('remoteToken')}</label>
        <input id="connect-token" type="password" bind:value={token} autocomplete="off" />
      </div>
      <label class="keep">
        <input type="checkbox" bind:checked={keepCopy} />
        {trShell('remoteKeepCopy')}
      </label>

      {#if shownError}
        <div class="alert" role="alert">{shownError}</div>
      {/if}

      <button class="cbtn" type="submit" disabled={pending}>
        {pending ? trShell('remoteConnecting') : trShell('remoteConnect')}
      </button>
    </form>

    <button class="try" type="button" disabled={pending} onclick={() => useLocal(retryDevice)}>
      <span class="d usb" aria-hidden="true"></span>
      <div>
        <b>{tr('connectUsb')}</b>
        <small>{tr('connectUsbNote')}</small>
      </div>
      <span class="go" aria-hidden="true">›</span>
    </button>

    <button class="try" type="button" disabled={pending} onclick={() => useLocal(useSimulator)}>
      <span class="d" aria-hidden="true"></span>
      <div>
        <b>{tr('connectTry')}</b>
        <small>{tr('connectTryNote')}</small>
      </div>
      <span class="go" aria-hidden="true">›</span>
    </button>
  </div>
</section>

<style>
  .connect {
    position: fixed;
    inset: 0;
    z-index: 10;
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 56px 20px 30px;
    overflow: auto;
    background: #0b0d10;
    color: #e8ebef;
  }
  .brand {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .logo {
    width: 52px;
    height: 52px;
    border-radius: 14px;
    background: linear-gradient(135deg, #1c2a1f, #132029);
    border: 1px solid #2a313b;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  h2 {
    margin: 6px 0 0;
    font-size: 22px;
  }
  p {
    margin: 0;
    color: #a4adb9;
    font-size: 13px;
  }
  .cmd {
    margin-top: 2px;
    color: #cfd5dd;
    font: 500 12px 'JetBrains Mono', ui-monospace, monospace;
  }
  .form {
    display: flex;
    flex-direction: column;
    gap: 12px;
    flex: 1;
    min-width: 0;
  }
  form {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .two {
    display: grid;
    grid-template-columns: 1fr 110px;
    gap: 10px;
  }
  .field label {
    display: block;
    margin: 0 0 5px 2px;
    color: #a4adb9;
    font-size: 12px;
    font-weight: 600;
  }
  .field input {
    width: 100%;
    height: 50px;
    padding: 0 14px;
    border-radius: 12px;
    border: 1px solid #2a313b;
    background: #0f1215;
    color: #e8ebef;
    font: 600 16px 'JetBrains Mono', ui-monospace, monospace;
  }
  .field input:focus {
    outline: 2px solid #8ab4ff;
    outline-offset: 1px;
  }
  .keep {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 44px;
    color: #c3cad4;
    font-size: 13px;
  }
  .alert {
    color: #ff9a8a;
    font-size: 13px;
    line-height: 1.45;
    text-wrap: pretty;
  }
  .cbtn {
    width: 100%;
    height: 52px;
    border: 0;
    border-radius: 12px;
    background: #3fd68a;
    color: #06210f;
    font-size: 16px;
    font-weight: 800;
  }
  .cbtn:disabled,
  .try:disabled {
    opacity: 0.6;
  }
  .try {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    min-height: 56px;
    padding: 0 14px;
    border-radius: 12px;
    border: 1px solid #232932;
    background: #12151a;
    color: inherit;
    text-align: left;
  }
  .try .d {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    flex: none;
    background: #8ab4ff;
  }
  .try .d.usb {
    background: #3fd68a;
  }
  .try b {
    display: block;
    font-size: 14px;
  }
  .try small {
    color: #6f7987;
    font: 500 12px 'JetBrains Mono', ui-monospace, monospace;
  }
  .try .go {
    margin-left: auto;
    color: #6f7987;
  }
  @media (orientation: landscape) {
    .connect {
      flex-direction: row;
      align-items: flex-start;
      gap: 28px;
      padding: 24px 40px;
    }
    .brand {
      width: 260px;
      flex: none;
      padding-top: 10px;
    }
  }
</style>

<script lang="ts" module>
  // Opzioni della finestra FFT, esportate per l'intestazione della sezione in ControlPanel.
  // L'etichetta della finestra rettangolare è un getter: si legge nella lingua corrente al momento dell'accesso.
  import { tr } from '../../i18n/msg/trigger'
  import type { CursorMode, WindowName } from '../../types'

  export const WINDOW_OPTIONS: { window: WindowName; label: string }[] = [
    { window: 'rectangular', get label() { return tr('windowRectangular') } },
    { window: 'hann', label: 'Hann' },
    { window: 'hamming', label: 'Hamming' },
    { window: 'blackmanHarris', label: 'Blackman-Harris' },
    { window: 'flatTop', label: 'Flat-top' },
  ]

  // Modi dei cursori nell'ordine del selettore; le etichette si leggono nella lingua corrente.
  export const CURSOR_OPTIONS: { mode: CursorMode; readonly label: string }[] = [
    { mode: 'off', get label() { return tr('cursorsOff') } },
    { mode: 'time', get label() { return tr('cursorsTime') } },
    { mode: 'voltage', get label() { return tr('cursorsVoltage') } },
    { mode: 'both', get label() { return tr('cursorsBoth') } },
  ]
</script>

<script lang="ts">
  // Corpo della sezione Display: finestra FFT, asse delle frequenze logaritmico, persistenza e cursori.
  import type { DisplayOptions } from '../../types'

  interface Props {
    display: DisplayOptions
    ondisplay: (display: DisplayOptions) => void
  }

  let { display, ondisplay }: Props = $props()

  function pickWindow(window: WindowName) {
    if (window !== display.window) ondisplay({ ...display, window })
  }

  function toggleLog() {
    ondisplay({ ...display, logFrequency: !display.logFrequency })
  }

  function togglePersistence() {
    ondisplay({ ...display, persistence: !display.persistence })
  }

  function pickCursors(cursors: CursorMode) {
    if (cursors !== display.cursors) ondisplay({ ...display, cursors })
  }

  function pickCursorChannel(cursorChannel: 0 | 1) {
    if (cursorChannel !== display.cursorChannel) ondisplay({ ...display, cursorChannel })
  }

  // Il canale conta solo per i cursori di tensione.
  const voltageCursors = $derived(display.cursors === 'voltage' || display.cursors === 'both')
</script>

<div style="display:flex;flex-direction:column;gap:6px">
  <div data-help="fftWindow" style="display:flex;flex-direction:column;gap:6px;padding:4px 0">
    <span style="font-size:13px;color:#c3cad4">{tr('fftWindow')}</span>
    <div style="display:flex;flex-wrap:wrap;gap:6px">
      {#each WINDOW_OPTIONS as option (option.window)}
        <button class="opt {option.window === display.window ? 'on' : ''}"
          aria-pressed={option.window === display.window} onclick={() => pickWindow(option.window)}>{option.label}</button>
      {/each}
    </div>
  </div>

  <div class="rw" data-help="logFrequency"><span class="lb">{tr('logFrequency')}</span>
    <button class="tgl {display.logFrequency ? 'on' : ''}" role="switch" aria-checked={display.logFrequency}
      aria-label={tr('logFrequency')} onclick={toggleLog}></button>
  </div>

  <div class="rw" data-help="persistence"><span class="lb">{tr('persistence')}</span>
    <button class="tgl {display.persistence ? 'on' : ''}" role="switch" aria-checked={display.persistence}
      aria-label={tr('persistence')} onclick={togglePersistence}></button>
  </div>

  <div data-help="cursors" style="display:flex;flex-direction:column;gap:6px;padding:4px 0">
    <span style="font-size:13px;color:#c3cad4">{tr('cursors')}</span>
    <div style="display:flex;flex-wrap:wrap;gap:6px" role="group" aria-label={tr('cursors')}>
      {#each CURSOR_OPTIONS as option (option.mode)}
        <button class="opt {option.mode === display.cursors ? 'on' : ''}"
          aria-pressed={option.mode === display.cursors} onclick={() => pickCursors(option.mode)}>{option.label}</button>
      {/each}
    </div>
    {#if voltageCursors}
      <div style="display:flex;gap:6px" role="group" aria-label={tr('cursorChannel')}>
        {#each [0, 1] as const as channel (channel)}
          <button class="opt {channel === display.cursorChannel ? 'on' : ''}" aria-pressed={channel === display.cursorChannel}
            onclick={() => pickCursorChannel(channel)}>CH{channel + 1}</button>
        {/each}
      </div>
    {/if}
  </div>
</div>

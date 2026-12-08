<script lang="ts">
  // Spiegazione unica a posizione fissa: con `active`, segue l'elemento più vicino con `data-help`
  // sotto il puntatore. Si apre sotto l'elemento, o sopra se sotto manca spazio, e resta nella finestra.
  // Su touch non c'è il passaggio del puntatore: un tocco su un elemento con spiegazione la mostra e la
  // tiene aperta, senza azionare il controllo; un tocco altrove la chiude e agisce normalmente.
  import { helpText, type HelpId } from './texts'

  interface Props {
    active: boolean
  }

  let { active }: Props = $props()

  const WIDTH = 300
  const GAP = 6
  const MARGIN = 8
  /** Oltre questa altezza l'elemento è un'area, come il display: la spiegazione va al suo interno, in basso a destra. */
  const AREA_HEIGHT = 160

  let anchor = $state<HTMLElement | null>(null)
  let box = $state<HTMLDivElement | null>(null)
  let pos = $state({ left: 0, top: 0, ready: false })

  const help = $derived(anchor ? helpText(anchor.dataset.help as HelpId) : undefined)

  /** Elemento con una spiegazione che contiene il bersaglio dell'evento, o null. */
  function helpTarget(event: Event): HTMLElement | null {
    const target = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-help]') : null
    return target && helpText(target.dataset.help as HelpId) ? target : null
  }

  function show(target: HTMLElement | null) {
    if (target !== anchor) {
      anchor = target
      pos = { ...pos, ready: false }
    }
  }

  function onOver(event: PointerEvent) {
    if (event.pointerType === 'mouse') show(helpTarget(event))
  }

  function onLeave(event: PointerEvent) {
    if (event.pointerType === 'mouse' && !event.relatedTarget) anchor = null
  }

  /** Ultimo tocco su un elemento con spiegazione: il click che segue non deve azionarlo. */
  let tapped: HTMLElement | null = null

  function onDown(event: PointerEvent) {
    if (event.pointerType === 'mouse') return
    tapped = helpTarget(event)
    show(tapped)
    // Ferma il trascinamento delle maniglie e degli slider sotto il dito.
    if (tapped) event.stopPropagation()
  }

  function onClick(event: MouseEvent) {
    if (!tapped) return
    tapped = null
    event.preventDefault()
    event.stopPropagation()
  }

  function place() {
    if (!anchor || !box) return
    const r = anchor.getBoundingClientRect()
    const w = box.offsetWidth
    const h = box.offsetHeight
    const clampX = (x: number) => Math.min(Math.max(MARGIN, x), window.innerWidth - w - MARGIN)
    if (r.height > AREA_HEIGHT) {
      pos = { left: clampX(r.right - w - 3 * MARGIN), top: Math.max(MARGIN, Math.min(r.bottom, window.innerHeight) - h - 4 * MARGIN), ready: true }
      return
    }
    const left = clampX(r.left)
    const below = r.bottom + GAP
    const top = below + h <= window.innerHeight - MARGIN ? below : Math.max(MARGIN, r.top - GAP - h)
    pos = { left, top, ready: true }
  }

  $effect(() => {
    if (!active) {
      anchor = null
      return
    }
    document.addEventListener('pointerover', onOver)
    document.addEventListener('pointerout', onLeave)
    document.addEventListener('pointerdown', onDown, true)
    document.addEventListener('click', onClick, true)
    window.addEventListener('scroll', place, true)
    return () => {
      document.removeEventListener('pointerover', onOver)
      document.removeEventListener('pointerout', onLeave)
      document.removeEventListener('pointerdown', onDown, true)
      document.removeEventListener('click', onClick, true)
      window.removeEventListener('scroll', place, true)
      tapped = null
    }
  })

  $effect(() => {
    if (help && box && !pos.ready) place()
  })
</script>

{#if active && help}
  <div bind:this={box} class="tip" role="tooltip"
    style="display:block;position:fixed;left:{pos.left}px;top:{pos.top}px;right:auto;width:{WIDTH}px;max-width:calc(100vw - {2 * MARGIN}px);z-index:1000;visibility:{pos.ready ? 'visible' : 'hidden'}">
    <b>{help.title}</b>{help.text}
  </div>
{/if}

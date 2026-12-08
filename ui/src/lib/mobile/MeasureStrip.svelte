<script lang="ts">
  // Striscia delle misure della variante mobile: schede dei canali attivi con il link alla tabella completa.
  import type { MeasureStripProps } from './types'
  import { compactMeasures } from './quick'
  import { tr } from '../i18n/msg/mobile'

  let { snapshot, enabled, onall, compact = false }: MeasureStripProps & { compact?: boolean } = $props()

  let cards = $derived(compactMeasures(snapshot, enabled))
</script>

<section class="measures" data-help="measurements">
  <div class="mhead">
    <span>{tr('measures')}</span>
    <button class="lnk" onclick={onall}>{tr('allMeasures')}</button>
  </div>

  {#if cards.length === 0}
    <p class="none">{tr('measuresNone')}</p>
  {:else}
    <div class="mgrid">
      {#each cards as card, i (i)}
        <div class="mcard">
          <div class="l"><i style="background:{card.color}"></i>{card.label}</div>
          <div class="v mono" class:compact>{card.value}</div>
        </div>
      {/each}
    </div>
  {/if}
</section>

<style>
  .measures {
    flex: none;
    padding: 10px 8px 0;
  }
  .mhead {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin: 0 2px 6px;
    font-size: 12px;
    font-weight: 700;
    color: #9aa3b2;
    text-transform: uppercase;
    letter-spacing: 0.06em;
  }
  .lnk {
    min-height: 44px;
    display: flex;
    align-items: center;
    background: transparent;
    border: 0;
    padding: 0 4px;
    color: #9db8ff;
    font-size: 13px;
    font-weight: 600;
    text-transform: none;
    letter-spacing: 0;
  }
  .mgrid {
    display: grid;
    grid-template-columns: repeat(2, 1fr);
    gap: 6px;
  }
  .mcard {
    padding: 8px 10px;
    border-radius: 10px;
    background: #141820;
    border: 1px solid #20262e;
  }
  .mcard .l {
    font-size: 11px;
    color: #8a94a3;
    font-weight: 600;
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .mcard .l i {
    width: 7px;
    height: 7px;
    border-radius: 2px;
    display: inline-block;
  }
  .mcard .v {
    font-size: 17px;
    font-weight: 700;
    margin-top: 1px;
  }
  .mcard .v.compact {
    font-size: 15px;
  }
  .none {
    margin: 0 2px;
    font-size: 13px;
    color: #8a94a3;
  }
</style>

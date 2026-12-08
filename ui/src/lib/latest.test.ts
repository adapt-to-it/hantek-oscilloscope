import { describe, expect, it } from 'vitest'
import { latestSender } from './latest'

/** Invio controllato a mano: ogni chiamata resta in sospeso finché il test non la risolve. */
function manualSend() {
  const calls: { value: number; resolve: () => void; reject: (e: unknown) => void }[] = []
  const send = (value: number) => new Promise<void>((resolve, reject) => calls.push({ value, resolve, reject }))
  return { calls, send }
}

const tick = () => new Promise((r) => setTimeout(r, 0))

describe('latestSender', () => {
  it('invia un valore alla volta e, alla fine di ciascuno, solo il più recente', async () => {
    const { calls, send } = manualSend()
    const s = latestSender(send, () => {})
    s.push(1)
    s.push(2)
    s.push(3)
    expect(calls.map((c) => c.value)).toEqual([1])
    calls[0].resolve()
    await tick()
    expect(calls.map((c) => c.value)).toEqual([1, 3])
    calls[1].resolve()
    await tick()
    expect(s.busy).toBe(false)
  })

  it("segnala l'errore con l'ultimo valore accettato", async () => {
    const { calls, send } = manualSend()
    const errors: [unknown, number | null][] = []
    const s = latestSender(send, (e, good) => errors.push([e, good]))
    s.push(1)
    calls[0].resolve()
    await tick()
    s.push(2)
    calls[1].reject('no')
    await tick()
    expect(errors).toEqual([['no', 1]])
  })

  it("non segnala un errore già superato da un valore più nuovo", async () => {
    const { calls, send } = manualSend()
    const errors: unknown[] = []
    const s = latestSender(send, (e) => errors.push(e))
    s.push(1)
    s.push(2)
    calls[0].reject('vecchio')
    await tick()
    calls[1].resolve()
    await tick()
    expect(errors).toEqual([])
  })
})

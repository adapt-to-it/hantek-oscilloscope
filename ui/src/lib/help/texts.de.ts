// Spiegazioni dei controlli in tedesco. Stesse chiavi e stesso limite di 250 caratteri di texts.ts.
import type { HelpId, HelpText } from './texts'

export const HELP_DE: Record<HelpId, HelpText> = {
  run: {
    title: 'Start',
    text: 'Die Taste startet die Erfassung und aktualisiert die Ansicht laufend. Sie dient dazu, ein Signal zu verfolgen, das sich über die Zeit ändert. Bei einem PWM-Signal mit 1 kHz siehst du die Form bei jedem Zyklus wiederkehren.',
  },
  stop: {
    title: 'Stopp',
    text: 'Die Taste hält die Erfassung an und lässt die letzte Kurve auf dem Bildschirm stehen. So untersuchst du das Signal, ohne dass es sich bewegt. Ist eine Flanke zu schnell zum Ablesen, halte an und betrachte sie in Ruhe.',
  },
  single: {
    title: 'Einzelerfassung',
    text: 'Die Taste nimmt genau eine Erfassung auf, sobald der Trigger auslöst, und hält dann an. Sie dient dazu, ein einmaliges Ereignis festzuhalten, etwa das Anlaufen eines Motors. Stelle vorher die passende Triggerflanke ein.',
  },
  triggerMode: {
    title: 'Triggermodus',
    text: 'Der Modus bestimmt, wann die Ansicht aktualisiert wird. Auto zeigt das Signal auch ohne Ereignis. Normal wartet auf ein Ereignis, das den Pegel überschreitet, sodass die Kurve stehen bleibt.',
  },
  triggerSource: {
    title: 'Triggerquelle',
    text: 'Wähle den Kanal, der den Trigger auslöst. Der Trigger ist der Punkt, an dem jede Erfassung beginnt. Liegt das Signal an Kanal 1 und eine Referenz an Kanal 2, wähle Kanal 1, um die Kurve zu stabilisieren.',
  },
  triggerKind: {
    title: 'Triggerart',
    text: 'Wähle, wodurch der Trigger auslöst, zum Beispiel eine Flanke oder eine Pulsbreite. Die Flanke ist die einfachste Option. Bei einem 1-kHz-Rechtecksignal zeigt der Flankentrigger jede Periode an derselben Stelle.',
  },
  triggerLevel: {
    title: 'Triggerpegel',
    text: 'Schwellenspannung, die das Signal kreuzen muss, damit der Trigger auslöst. Du kannst auch das Dreieck am rechten Bildschirmrand ziehen.',
  },
  triggerSlope: {
    title: 'Triggerflanke',
    text: 'Wähle, ob der Trigger auf der steigenden, der fallenden oder auf beiden Flanken auslöst. Die steigende Flanke ist der Übergang von niedrig nach hoch. Bei einem 1-kHz-Rechteck liefert sie ein stabiles Bild jeder Periode.',
  },
  hysteresis: {
    title: 'Hysterese',
    text: 'Spielraum um den Triggerpegel. Das Signal muss ihn verlassen, bevor ein neuer Trigger akzeptiert wird, damit Rauschen keine Mehrfachauslösung verursacht.',
  },
  holdoff: {
    title: 'Holdoff',
    text: 'Mindestzeit zwischen zwei aufeinanderfolgenden Triggern. Nützlich bei Burst-Signalen oder vielen dicht liegenden Flanken, damit immer dieselbe Stelle erfasst wird.',
  },
  pretrigger: {
    title: 'Pretrigger',
    text: 'Zeigt einen Teil des Signals vor dem Trigger, damit du siehst, was vor dem Ereignis passiert. Das hilft bei der Suche nach der Ursache einer Störung. Bei einem Störpuls von 10 ms zeigt der Pretrigger den Abschnitt davor.',
  },
  timePerDiv: {
    title: 'Zeitbasis',
    text: 'Legt fest, wie viel Zeit eine Rasterteilung des Bildschirms darstellt. Ein kleiner Wert zeigt schnelle Details, ein großer ein langes Intervall. Bei einem 1-kHz-PWM-Signal zeigen 200 µs/Div zwei Perioden.',
  },
  horizontalOffset: {
    title: 'Horizontale Position',
    text: 'Verschiebt die Ansicht in der Zeit nach rechts oder links. So siehst du einen Signalabschnitt, der nicht auf dem Bildschirm liegt. Liegt ein Ereignis 5 ms nach dem Trigger, verschiebe die Ansicht um 5 ms, um es in die Mitte zu holen.',
  },
  channelEnable: {
    title: 'Kanal aktivieren',
    text: 'Zeigt oder verbirgt die Kurve eines Kanals. Ein ausgeblendeter Kanal schafft Platz, wenn du den anderen betrachtest. Bei zwei angeschlossenen Signalen aktiviere nur Kanal 1, um ihn besser zu sehen.',
  },
  voltsPerDiv: {
    title: 'Volt pro Teilung',
    text: 'Legt fest, wie viel Spannung eine vertikale Rasterteilung darstellt. Ein kleiner Wert vergrößert schwache Signale, ein großer lässt starke Signale auf den Bildschirm passen. Ein Signal von 0 bis 3 V siehst du bei 1 V/Div vollständig.',
  },
  verticalOffset: {
    title: 'Vertikale Position',
    text: 'Verschiebt die Nulllinie des Kanals nach oben oder unten. So trennst du zwei Kurven, die sich überlagern. Bei zwei gleichen Signalen verschiebe eines um zwei Teilungen, um beide zu sehen.',
  },
  probe: {
    title: 'Tastkopf',
    text: 'Gibt das Teilerverhältnis des angeschlossenen Tastkopfs an, zum Beispiel 1x oder 10x. Das Gerät korrigiert die angezeigten Volt entsprechend. Bei einem 10x-Tastkopf wähle 10x, um die echte Schaltungsspannung zu lesen.',
  },
  coupling: {
    title: 'Kopplung',
    text: 'Wähle, ob das Signal mit Gleichanteil (DC) oder ohne ihn (AC) durchgelassen wird. Bei DC siehst du das ganze Signal, bei AC nur die Änderungen. Bei 5 V mit kleiner Welligkeit nutze AC, um sie zu sehen.',
  },
  cursors: {
    title: 'Cursor',
    text: 'Zeigt zwei verschiebbare Linien über dem Diagramm, um Zeiten und Spannungen genau abzulesen. Sie messen den Abstand zwischen zwei Punkten. Setze sie bei einer 1-kHz-Welle auf zwei steigende Flanken, um 1 ms Periode abzulesen.',
  },
  view: {
    title: 'Ansicht',
    text: 'Die Auswahl ändert, was das Diagramm zeigt. Die Zeitansicht zeigt die Welle, das Spektrum die enthaltenen Frequenzen. Bei einem 1-kHz-Signal zeigt das Spektrum eine Spitze bei etwa 1 kHz.',
  },
  fftWindow: {
    title: 'FFT-Fenster',
    text: 'Wähle das Fenster, das die Ränder des Signals vor der Frequenzanalyse abschwächt. Jedes Fenster wägt Frequenz- und Amplitudengenauigkeit ab. Bei einem reinen Signal liefert das Flat-Top-Fenster die genaueste Spitzenamplitude.',
  },
  persistence: {
    title: 'Nachleuchten',
    text: 'Lässt frühere Kurven langsam verblassen, statt sie sofort zu löschen. So siehst du, wie stark das Signal über die Zeit schwankt. Bei einem Signal mit leichtem Flankenjitter zeigt das Nachleuchten das Schwankungsband.',
  },
  measurements: {
    title: 'Messwerte',
    text: 'Zeigt aus dem Signal berechnete Werte, etwa Maximalspannung, Frequenz und Anstiegszeit. Sie werden bei jeder Erfassung aktualisiert. Bei einem 1-kHz-Rechteck zeigt das Panel eine Frequenz nahe 1 kHz.',
  },
  vpp: {
    title: 'Spitze-Spitze-Spannung',
    text: 'Zeigt die Differenz zwischen dem Maximal- und dem Minimalwert des Signals. Sie sagt, wie weit das Signal insgesamt schwingt. Bei einer Welle von 0 bis 5 V zeigt die Messung etwa 5 V.',
  },
  vrms: {
    title: 'Effektivspannung',
    text: 'Zeigt den Effektivwert des Signals, also die Gleichspannung mit derselben Heizwirkung. Er dient der Beurteilung der Leistung eines Wechselsignals. Bei einer Sinuskurve mit 1 V Spitze beträgt er etwa 0,71 V.',
  },
  vacRms: {
    title: 'Vac rms',
    text: 'Effektivwert nur des Wechselanteils, ohne den Gleichanteil.',
  },
  frequency: {
    title: 'Frequenz',
    text: 'Zeigt, wie oft sich das Signal pro Sekunde wiederholt. Sie dient dazu, die Frequenz eines Oszillators oder PWM-Signals zu prüfen. Bei einem auf 1 kHz eingestellten PWM zeigt die Messung einen Wert nahe 1 kHz.',
  },
  duty: {
    title: 'Tastverhältnis',
    text: 'Anteil der Periode, in dem das Signal auf hohem Pegel liegt.',
  },
  riseTime: {
    title: 'Anstiegszeit',
    text: 'Zeit, die die Flanke von 10 % auf 90 % der Amplitude braucht. Je kürzer, desto steiler die Flanke.',
  },
  thd: {
    title: 'Klirrfaktor',
    text: 'Zeigt in Prozent, wie weit das Signal von einer reinen Sinuskurve abweicht. Er dient dazu, die Qualität eines Verstärker- oder Oszillatorsignals zu prüfen. Bei einem sauberen Sinus liegt der Wert nahe null.',
  },
  phase: {
    title: 'Phase',
    text: 'Zeigt die Phasenverschiebung zwischen zwei Signalen gleicher Frequenz in Grad. Sie sagt, ob ein Signal dem anderen nachläuft. Bei zwei 1-kHz-Wellen, die eine Viertelperiode versetzt sind, zeigt die Messung etwa 90 Grad.',
  },
  sampleRate: {
    title: 'Abtastrate',
    text: 'Zeigt, wie viele Abtastwerte pro Sekunde das Gerät vom Signal nimmt. Mehr Werte liefern feinere Details, füllen aber den Speicher schneller. Bei 1 MS/s hat eine 1-kHz-Welle etwa tausend Werte pro Zyklus.',
  },
  recordLength: {
    title: 'Aufnahmelänge',
    text: 'Zeigt, wie viele Abtastwerte eine Erfassung aufnimmt. Eine lange Aufnahme deckt mehr Zeit mit mehr Details ab, braucht aber mehr Rechenaufwand. Das Gerät berechnet sie aus Zeitbasis und Abtastrate.',
  },
  memoryDepth: {
    title: 'Speichertiefe',
    text: 'Begrenzt die Abtastwerte pro Kanal in einem Frame. Unter Auto sinkt die Abtastrate bei langen Zeitbasen, und die Frames werden kleiner. Bei einem entfernten Oszilloskop über schwaches WLAN wähle 10k.',
  },
  math: {
    title: 'Mathematikfunktionen',
    text: 'Berechnet eine Kurve M aus CH1 und CH2: Summe, Differenz oder Produkt. Ableitung und Integral nutzen nur CH1. Die Kurve M erscheint auf dem Bildschirm wie ein weiterer Kanal.',
  },
  filter: {
    title: 'Filter',
    text: 'Wendet auf den Kanal einen Tiefpass, Hochpass oder Bandpass an. Der Tiefpass dämpft schnelles Rauschen, der Hochpass den Gleichanteil. Bei einem verrauschten Signal senke die Grenzfrequenz.',
  },
  classify: {
    title: 'Signalklassifizierung',
    text: 'Erkennt die Signalart des Kanals: Gleichspannung, Rauschen, Takt, PWM, seriell oder Burst. Sie nennt die passendsten Decoder und schätzt die Datenrate. Bei einer seriellen Leitung schlägt die Klasse den Decoder vor.',
  },
  recording: {
    title: 'Aufzeichnung',
    text: 'Speichert die Frames als CSV, NPY oder WAV in h6022-recordings. Mit einem entfernten Gerät wird auf dem Server aufgezeichnet und die Datei dann in Downloads geladen. Stopp manuell oder nach Frames oder Sekunden; oben steht REC.',
  },
  decoder: {
    title: 'Decoder',
    text: 'Dekodiert eine serielle Leitung UART, I2C oder CAN und zeigt die Bytes unter dem Bildschirm. Wähle Kanal, Schwelle und Datenrate der Leitung. Bei falschem Protokoll sind die Anzeigen fehlerhaft oder fehlen.',
  },
  mcp: {
    title: 'MCP-Server',
    text: 'Der MCP-Server startet mit der Anwendung auf Port 6022: Ein Client wie Claude Code misst, erfasst und dekodiert damit. Mit einem entfernten Gerät ist er aus: Agenten nutzen den MCP-Server des entfernten Rechners.',
  },
  device: {
    title: 'Gerät',
    text: 'Datenquelle: 6022BE über USB, Simulator oder ein entferntes 6022BE. Remote verbinden… koppelt an ein h6022 serve --lan im Netz mit Host, Port und Token. Das Menü zeigt Zustand, Host und Platz; Trennen lässt keine Quelle.',
  },
  trend: {
    title: 'Messwertverlauf',
    text: 'Zeigt, wie sich ein Messwert über die Zeit ändert, Erfassung für Erfassung. So bemerkst du eine langsame Drift, die in der einzelnen Kurve nicht sichtbar ist. Sinkt eine Versorgung langsam, zeigt der Verlauf den Abfall.',
  },
  explain: {
    title: 'Erklärungen',
    text: 'Schaltet diese Erklärungen ein oder aus. Bei aktivem Modus lies mit dem Mauszeiger über einem Bedienelement, wofür es dient. Die Taste i macht dasselbe.',
  },
  status: {
    title: 'Erfassungsstatus',
    text: 'Zeigt, ob die Erfassung läuft, angehalten ist oder auf einen Trigger wartet. Im Modus Normal bedeutet „Wartet“, dass kein Ereignis die Triggerbedingung erfüllt.',
  },
  scope: {
    title: 'Bildschirm',
    text: 'Zeigt die Kurven über der Zeit. Fahre mit dem Mauszeiger darüber, um Zeit und Spannungen an dieser Stelle zu lesen. Ziehe die Marker links, um die Kanäle zu verschieben, und das T-Dreieck rechts für den Triggerpegel.',
  },
  panelTabs: {
    title: 'Panel-Reiter',
    text: 'Steuerung vereint Kanäle, Zeitbasis, Trigger und Bildschirm. Decoder konfiguriert die Protokolldekodierung. Werkzeuge enthält Aufzeichnung, Klassifizierung, Mathematik und Filter.',
  },
  logFrequency: {
    title: 'Logarithmische Achse',
    text: 'Zeigt die Frequenzachse des Spektrums logarithmisch. So siehst du tiefe und hohe Harmonische zusammen, zum Beispiel von 50 Hz bis 50 kHz.',
  },
  pulsePolarity: {
    title: 'Pulspolarität',
    text: 'Wähle, ob die positiven Pulse gemessen werden, also über dem Pegel, oder die negativen, unter dem Pegel.',
  },
  pulseWidth: {
    title: 'Pulsbreite',
    text: 'Der Trigger löst aus, wenn ein Puls kürzer, länger, innerhalb oder außerhalb der eingestellten Grenzen dauert. Er dient dazu, einen fehlerhaften Puls in einem PWM-Zug zu erfassen.',
  },
  runt: {
    title: 'Runt-Trigger',
    text: 'Löst bei einem Puls aus, der die untere Schwelle überschreitet, die obere aber nicht erreicht. Er findet schwache Pulse in einem Digitalsignal, zum Beispiel bei einer instabilen Versorgung.',
  },
  windowTrigger: {
    title: 'Fenstertrigger',
    text: 'Löst aus, wenn das Signal in das Band zwischen unterer und oberer Schwelle eintritt oder es verlässt. Er dient dazu, eine Spannung zu überwachen, die in einem Bereich bleiben muss.',
  },
  timeoutTrigger: {
    title: 'Timeout-Trigger',
    text: 'Löst aus, wenn das Signal die gewählte Flanke über die eingestellte Zeit nicht zeigt. Er dient dazu, einen stehenden Takt oder einen inaktiven Bus zu erfassen.',
  },
  patternTrigger: {
    title: 'Mustertrigger',
    text: 'Löst aus, wenn beide Kanäle die gewählte Kombination aus hohem und niedrigem Pegel annehmen. Der Wert „egal“ nimmt den Kanal aus dem Vergleich heraus.',
  },
  logicTrigger: {
    title: 'Logiktrigger',
    text: 'Jeder Kanal hat eine Bedingung: Flanke, hoch, niedrig oder ignorieren. AND löst aus, wenn alle wahr sind, OR wenn eine genügt. Er erfasst ein Ereignis, das an einem der beiden Kanäle auftreten kann.',
  },
  otherLevel: {
    title: 'Pegel des anderen Kanals',
    text: 'Schwelle des Kanals, der nicht die Quelle ist. So hat jeder Kanal bei Logik- und A → B-Trigger seinen eigenen Pegel.',
  },
  sequenceTrigger: {
    title: 'A → B-Trigger',
    text: 'Die Flanke A am Quellkanal schärft den Trigger. Die Erfassung löst bei der ersten Flanke B am anderen Kanal aus, die zum Zeitpunkt null wird. Er misst Ursache und Wirkung.',
  },
  sequenceDelay: {
    title: 'Verzögerung B',
    text: 'Mindestzeit zwischen Flanke A und Flanke B. Früher eintreffende B-Flanken werden ignoriert. Bei 0 gilt die erste B-Flanke nach A.',
  },
  vmax: {
    title: 'Vmax',
    text: 'Höchste Spannung im sichtbaren Fenster. Enthält Spitzen und Störungen.',
  },
  vmin: {
    title: 'Vmin',
    text: 'Niedrigste Spannung im sichtbaren Fenster. Enthält Spitzen und Störungen.',
  },
  vmean: {
    title: 'Vmittel',
    text: 'Mittelwert der Spannung im Fenster. Entspricht dem Gleichanteil des Signals.',
  },
  vtop: {
    title: 'Vtop',
    text: 'Stabiler hoher Pegel des Signals, aus dem Spannungshistogramm berechnet. Anders als Vmax ohne Überschwinger und Spitzen.',
  },
  vbase: {
    title: 'Vbase',
    text: 'Stabiler niedriger Pegel des Signals, aus dem Spannungshistogramm berechnet. Anders als Vmin ohne Unterschwinger und Spitzen.',
  },
  vamp: {
    title: 'Amplitude',
    text: 'Differenz zwischen Vtop und Vbase. Beim Rechteck ist sie der echte Hub zwischen beiden Pegeln, ohne Spitzen.',
  },
  fallTime: {
    title: 'Abfallzeit',
    text: 'Zeit, die das Signal braucht, um von 90 % auf 10 % der Amplitude zu fallen. Sie beurteilt die Geschwindigkeit eines Digitalausgangs.',
  },
  overshoot: {
    title: 'Überschwingen',
    text: 'Wie weit das Signal nach einer Flanke über Vtop hinausgeht, in Prozent der Amplitude. Ein hoher Wert deutet auf Resonanzen oder eine nicht angepasste Last hin.',
  },
  period: {
    title: 'Periodendauer',
    text: 'Dauer eines vollständigen Signalzyklus, also der Kehrwert der Frequenz. Zeigt „—“, wenn das Fenster keine ganze Periode enthält.',
  },
  pulseWidthMeasure: {
    title: 'Pulsbreite',
    text: 'Dauer des hohen (+) und des niedrigen (−) Teils eines Zyklus, gemessen bei halber Amplitude.',
  },
  edges: {
    title: 'Flanken',
    text: 'Anzahl der steigenden und fallenden Flanken im sichtbaren Fenster.',
  },
  delay: {
    title: 'Verzögerung CH1–CH2',
    text: 'Zeit zwischen einer Flanke von CH1 und der entsprechenden Flanke von CH2. Sie misst die Latenz einer Schaltung.',
  },
  decoderProtocol: {
    title: 'Protokoll',
    text: 'Wähle das zu dekodierende Protokoll, zum Beispiel UART, I2C oder CAN. Die Parameter darunter ändern sich je nach Protokoll.',
  },
  decoderChannel: {
    title: 'Decoder-Kanal',
    text: 'Wähle den Kanal, der das zu dekodierende Signal führt.',
  },
  decoderThreshold: {
    title: 'Decoder-Schwelle',
    text: 'Spannung, die logisch 0 von 1 trennt. Bei automatischer Schwelle nutzt der Decoder die Mitte zwischen hohem und niedrigem Pegel des Signals.',
  },
  engine: {
    title: 'Engine',
    text: 'Datenquelle und Anzahl der angezeigten Frames pro Sekunde. Die gemessene Abtastrate zeigt, wie viele Abtastwerte tatsächlich vom Gerät ankommen.',
  },
}

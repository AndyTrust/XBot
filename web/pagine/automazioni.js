// Automazioni (n8n): stato di n8n e WAHA, flussi del modulo, editor dietro il login.

import { api } from '../api.js';
import { el, quandoBreve } from '../util.js';

export async function paginaAutomazioni() {
  const r = await api.statoAutomazioni();
  return [
    el('p.nota', { 'data-pagina': 'automazioni' },
      'n8n gira accanto a XBot. I messaggi WhatsApp arrivano da WAHA al webhook di XBot, che li consegna al flusso e, se è impostato, a un assistente.'),
    el('div.riquadro-titolo', {}, 'Collegamenti'),
    el('div.riquadro', {},
      rigaNodo('n8n', r.n8n),
      rigaNodo('WAHA', r.waha),
      el('div.coppia', {}, el('span', {}, 'Segreto del webhook'),
        el('span', {}, r.segreto_webhook ? 'impostato' : 'manca XBOT_WAHA_SEGRETO')),
      el('div.coppia', {}, el('span', {}, 'Inoltro a n8n'),
        el('span', {}, r.webhook_n8n ? 'acceso' : 'spento')),
      r.assistente ? el('div.coppia', {}, el('span', {}, 'Assistente'), el('span', {}, r.assistente)) : null),
    el('div.riquadro-titolo', {}, 'Ultimo evento'),
    el('div.riquadro', {}, ultimo(r.ultimo_evento)),
    el('div.riquadro-titolo', {}, 'Flussi del modulo'),
    el('div.riquadro.elenco', {}, flussi(r.flussi)),
    el('p.nota', {}, 'Sono esempi con segnaposto. I flussi veri restano sulla VPS, fuori dal repository.'),
    el('div.riga-tasti', {},
      el('a.tasto.primario', {
        href: (r.n8n && r.n8n.editor) || '/n8n/',
        target: '_blank',
        rel: 'noopener',
      }, 'Apri l\'editor n8n')),
  ];
}

function rigaNodo(nome, nodo) {
  const n = nodo || {};
  let testo = 'non configurato';
  let classe = '';
  if (n.configurato) {
    if (n.raggiungibile) {
      testo = 'raggiungibile';
      classe = 'ok';
    } else {
      testo = n.motivo ? `non raggiungibile (${n.motivo})` : 'non raggiungibile';
      classe = 'no';
    }
  }
  return el('div.coppia', {},
    el('span', {}, nome),
    el('span', {}, el('span', { class: `punto-stato ${classe}` }), testo));
}

function ultimo(e) {
  if (!e) return el('p.nota.vuota', {}, 'Nessun evento da quando il server è acceso.');
  const pezzi = [e.evento || 'evento'];
  if (e.ignorato) pezzi.push(`ignorato: ${e.ignorato}`);
  if (e.proprio) pezzi.push('nostro');
  if (e.da) pezzi.push(e.da);
  if (Number.isFinite(e.lunghezza)) pezzi.push(`${e.lunghezza} caratteri`);
  if (e.inoltrato_n8n) pezzi.push('inoltrato a n8n');
  if (e.inoltrato_assistente) pezzi.push('inoltrato all\'assistente');
  if (e.errore) pezzi.push(e.errore);
  const quando = Number.isFinite(e.ricevuto_ms) ? quandoBreve(e.ricevuto_ms) : '';
  return el('div.coppia', {},
    el('span', {}, pezzi.join(' · '), quando ? el('small', {}, quando) : null),
    el('span', {}, e.errore ? 'errore' : (e.ignorato ? 'ignorato' : 'ricevuto')));
}

function flussi(elenco) {
  const lista = Array.isArray(elenco) ? elenco : [];
  if (!lista.length) return el('p.nota.vuota', {}, 'Nessun flusso nel modulo.');
  return lista.map((f) => el('div.riga-elenco', {},
    el('div.riga-testi', {},
      el('strong', {}, f.nome || f.id || 'Flusso'),
      el('small', {}, [f.file, f.webhook].filter(Boolean).join(' · ')))));
}

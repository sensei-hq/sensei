// Release-toggle nav gating (#549). Pure helpers shared by the three rails:
// entries tagged with a module id drop when that module is off; untagged
// entries (core plumbing) always stay; groups left empty drop with their
// children. Separators survive only between visible entries.
import { describe, it, expect } from 'vitest';
import { filterNavByModule, type GatedNavEntry } from './toggles.js';

const link = (text: string, module?: string): GatedNavEntry => ({ text, module });
const group = (text: string, children: GatedNavEntry[]): GatedNavEntry => ({ text, children });
const sep = (): GatedNavEntry => ({ type: 'separator' });

describe('filterNavByModule', () => {
	it('keeps untagged entries and on-module entries', () => {
		const out = filterNavByModule([link('Home'), link('Relay', 'relay-runs-autonomy')], {
			'relay-runs-autonomy': true
		});
		expect(out.map((e) => ('text' in e ? e.text : 'sep'))).toEqual(['Home', 'Relay']);
	});

	it('drops off-module entries', () => {
		const out = filterNavByModule([link('Home'), link('Tickets', 'delivery-trackers')], {
			'delivery-trackers': false
		});
		expect(out.map((e) => ('text' in e ? e.text : 'sep'))).toEqual(['Home']);
	});

	it('drops groups left empty and their orphan separators', () => {
		const out = filterNavByModule(
			[
				link('Home'),
				sep(),
				group('Work', [link('Tickets', 'delivery-trackers')]),
				sep(),
				link('Help')
			],
			{ 'delivery-trackers': false }
		);
		expect(out.map((e) => ('text' in e ? e.text : 'sep'))).toEqual(['Home', 'Help']);
	});

	it('unknown modules read as on (fail open for nav — the daemon 404s)', () => {
		const out = filterNavByModule([link('X', 'not-a-module')], {});
		expect(out).toHaveLength(1);
	});
});

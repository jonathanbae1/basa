import type { Placement } from '@floating-ui/dom';

// Placement is floating-ui's "side-alignment"; Base UI takes the two apart
export function sides(placement: Placement): { side: 'top' | 'bottom' | 'left' | 'right'; align: 'start' | 'center' | 'end' } {
  const [side, align = 'center'] = placement.split('-') as ['top' | 'bottom' | 'left' | 'right', ('start' | 'end')?];
  return { side, align };
}

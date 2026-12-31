import { useEffect, useState } from 'react';
import { take, type WORKSPACE_SHORTCUTS } from './intent';

export function useDestination(screen: string) {
  type Destination = { id: keyof typeof WORKSPACE_SHORTCUTS; alphaId?: string };
  const [destination, setDestination] = useState<Destination | null>(() => take(`${screen}.destination`));
  useEffect(() => {
    function refresh() { setDestination(take(`${screen}.destination`)); }
    window.addEventListener(`pw:${screen}-destination`, refresh);
    return () => window.removeEventListener(`pw:${screen}-destination`, refresh);
  }, [screen]);
  return [destination, setDestination] as const;
}

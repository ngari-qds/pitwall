import { createContext, useContext } from 'react';

/**
 * Whether the screen a component sits on is the one showing. Screens stay mounted after a visit
 * (so unsaved work survives switching screens); their polling pauses while hidden and reloads as
 * soon as they show again. Outside a screen (dialogs, tests) it is always true.
 */
export const ScreenActive = createContext(true);

export const useScreenActive = () => useContext(ScreenActive);

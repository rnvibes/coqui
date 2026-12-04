// The page's own state, asked of the app (see ui-state.js).
import { invoke } from './bridge.js';
import { createUiState } from './ui-state.js';

export const uiStore = createUiState(invoke);

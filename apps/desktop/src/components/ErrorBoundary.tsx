import { Component, type ErrorInfo, type ReactNode } from 'react';
import { Button, Callout } from '@pitwall/ui';

interface Props {
  /** What failed, as the person knows it ("the Rulebook", "Data"). */
  name: string;
  children: ReactNode;
}

interface State {
  error: Error | null;
}

/**
 * Keeps an error in one screen or panel to that screen or panel: it says what failed and offers to
 * try again, and the rest of the app keeps working (a render error would otherwise blank all of it).
 */
export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error(`${this.props.name} failed`, error, info.componentStack);
  }

  render() {
    if (!this.state.error) return this.props.children;
    return (
      <Callout tone="danger" title={`${this.props.name} could not be shown`} role="alert">
        <span className="grid gap-2" data-pilot-problem>
          <span className="text-sm">
            Something in it went wrong ({this.state.error.message || 'unknown error'}). Everything else keeps working, and nothing was lost.
          </span>
          <span>
            <Button size="sm" variant="outline" onClick={() => this.setState({ error: null })}>
              Try again
            </Button>
          </span>
        </span>
      </Callout>
    );
  }
}

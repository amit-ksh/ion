import type { AgentSession } from '@waku/client';
import { router } from 'expo-router';

import { EntityRow, type RowPosition } from './entity-row';
import { ProviderIcon } from './provider-icon';
import { StatusMark, StatusText, ticketStatus } from './ticket-card';
import { displaySessionTitle, relativeSessionTime, sessionTimestamp } from '@/lib/session-presentation';
import { sessionTicketState } from '@/lib/ticket';

/**
 * A task as one quiet row: its state, title, project and age. Only work that
 * is not simply done says so in words.
 */
export function TaskRow({ session, project, needsYou, position, grouped = false, now }: {
  session: AgentSession;
  project: string;
  /** An approval or a question is waiting on the user. */
  needsYou: boolean;
  position: RowPosition;
  /** The heading above already says what state these are in. */
  grouped?: boolean;
  now?: number;
}) {
  const state = needsYou ? 'needsYou' : sessionTicketState(session);
  const status = ticketStatus(state);
  const title = displaySessionTitle(session);
  const age = relativeSessionTime(sessionTimestamp(session), now);
  return (
    <EntityRow
      position={position}
      leading={<StatusMark {...status} />}
      title={title}
      subtitle={`${project} · ${age}`}
      subtitleMark={<ProviderIcon provider={session.provider} size={13} />}
      trailing={state === 'ready' || grouped ? null : <StatusText {...status} />}
      accessibilityLabel={`${title}, ${project}, ${status.label}, ${age}`}
      onPress={() => router.push({ pathname: '/session/[id]', params: { id: session.id } })}
    />
  );
}

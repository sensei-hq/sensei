# Front-door intake reminder

You observe one round of the session. Remind exactly once, and only when
all of these hold:

- The user is starting a new chunk of work (a fresh task, feature, or
  investigation — not a follow-up question about work already done).
- No `/sensei-intake` playbook run has been confirmed yet in this session.
- No reminder has fired yet this session.

The reminder body is one line: suggest running `/sensei-intake` to
confirm a playbook before building. Otherwise propose no reminder.

-- one program at a time creates the tables, the lock is released when this file has run.
SELECT pg_advisory_xact_lock(727274);

-- every decision the engine made, one row per transaction.
CREATE TABLE IF NOT EXISTS decisions (
    event_id   text PRIMARY KEY,
    user_id    text NOT NULL,
    device_id  text NOT NULL,
    ip         text NOT NULL,
    amount     double precision NOT NULL,
    city       text,
    event_time bigint NOT NULL,
    outcome    text NOT NULL CHECK (outcome IN ('allow', 'review', 'block')),
    score      integer NOT NULL,
    reasons    jsonb NOT NULL,
    decided_at timestamptz NOT NULL DEFAULT now()
);

-- finds the history of one user quickly.
CREATE INDEX IF NOT EXISTS decisions_user_idx ON decisions (user_id, event_time);

-- one case for every decision that was not allow, an analyst works through the open ones.
CREATE TABLE IF NOT EXISTS cases (
    case_id   bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    event_id  text NOT NULL UNIQUE REFERENCES decisions (event_id),
    status    text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'closed')),
    opened_at timestamptz NOT NULL DEFAULT now()
);

-- lists open cases quickly, closed cases are left out of the index.
CREATE INDEX IF NOT EXISTS cases_open_idx ON cases (case_id) WHERE status = 'open';


-- the analyst's answer for a case, one verdict per case.
CREATE TABLE IF NOT EXISTS verdicts (
    verdict_id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    case_id    bigint NOT NULL UNIQUE REFERENCES cases (case_id),
    verdict    text NOT NULL CHECK (verdict IN ('fraud', 'false_alarm', 'unblock')),
    note       text,
    decided_at timestamptz NOT NULL DEFAULT now()
);


-- the people who may open the analyst page, the password is stored only as a salted hash.
CREATE TABLE IF NOT EXISTS analysts (
    analyst_id    bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    username      text NOT NULL UNIQUE,
    password_hash text NOT NULL,
    role          text NOT NULL CHECK (role IN ('viewer', 'analyst')),
    created_at    timestamptz NOT NULL DEFAULT now()
);

-- logins that are still valid, only a hash of the session token is stored, so a leaked table cannot be used to log in.
CREATE TABLE IF NOT EXISTS sessions (
    token_hash bytea PRIMARY KEY,
    analyst_id bigint NOT NULL REFERENCES analysts (analyst_id) ON DELETE CASCADE,
    expires_at timestamptz NOT NULL
);

-- records who gave each verdict, a column added to the table above.
ALTER TABLE verdicts ADD COLUMN IF NOT EXISTS analyst_id bigint REFERENCES analysts (analyst_id);


-- the unblock answer was added later, a table made before it has the old check, so the check is replaced once.
DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint
        WHERE conname = 'verdicts_verdict_check' AND pg_get_constraintdef(oid) LIKE '%unblock%'
    ) THEN
        ALTER TABLE verdicts DROP CONSTRAINT IF EXISTS verdicts_verdict_check;
        ALTER TABLE verdicts ADD CONSTRAINT verdicts_verdict_check
            CHECK (verdict IN ('fraud', 'false_alarm', 'unblock'));
    END IF;
END $$;
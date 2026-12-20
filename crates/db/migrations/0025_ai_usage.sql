-- Reserve a request before dispatch. No prompt, output, API key, or upstream
-- error body belongs here. Unknown usage is distinct from a free request.
CREATE TABLE ai_usage (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7),
    org_id uuid NOT NULL,
    term_id uuid NOT NULL,
    created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    task text NOT NULL CHECK (task ~ '^[a-z][a-z_]{0,63}$'),
    provider text NOT NULL CHECK (provider IN ('openai','anthropic','google','ollama')),
    model text NOT NULL CHECK (model ~ '^[A-Za-z0-9._:/@-]{1,128}$'),
    state text NOT NULL DEFAULT 'pending'
        CHECK (state IN ('pending','completed','cancelled','failed')),
    finished_at timestamptz,
    input_tokens bigint CHECK (input_tokens BETWEEN 0 AND 4294967295),
    output_tokens bigint CHECK (output_tokens BETWEEN 0 AND 4294967295),
    cost_won bigint CHECK (cost_won >= 0 AND (provider <> 'ollama' OR cost_won = 0)),
    FOREIGN KEY (org_id, term_id) REFERENCES terms(org_id, id),
    FOREIGN KEY (org_id, created_by) REFERENCES users(org_id, id),
    CHECK ((state = 'pending') = (finished_at IS NULL)),
    CHECK ((state = 'completed') = (input_tokens IS NOT NULL)),
    CHECK ((state = 'completed') = (output_tokens IS NOT NULL)),
    CHECK ((state = 'completed') = (cost_won IS NOT NULL))
);
CREATE INDEX ai_usage_month ON ai_usage(org_id, created_at);
CREATE INDEX ai_usage_member_month ON ai_usage(org_id, created_by, created_at);

-- Restrict even concurrent writers to a single settlement of each request.
CREATE FUNCTION finish_ai_usage_once() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF OLD.state <> 'pending' OR NEW.state = 'pending'
       OR ROW(OLD.id, OLD.org_id, OLD.term_id, OLD.created_by, OLD.created_at, OLD.task, OLD.provider, OLD.model)
          IS DISTINCT FROM
          ROW(NEW.id, NEW.org_id, NEW.term_id, NEW.created_by, NEW.created_at, NEW.task, NEW.provider, NEW.model)
    THEN
        RAISE EXCEPTION 'invalid AI usage transition' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER ai_usage_transition BEFORE UPDATE ON ai_usage
    FOR EACH ROW EXECUTE FUNCTION finish_ai_usage_once();

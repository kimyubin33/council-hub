-- Only verified Google subjects are stored. Email is never the login key.
CREATE TABLE google_identities (
    org_id uuid NOT NULL,
    user_id uuid NOT NULL,
    subject text NOT NULL CHECK (length(subject) BETWEEN 1 AND 255),
    linked_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (org_id, subject),
    UNIQUE (org_id, user_id),
    FOREIGN KEY (org_id, user_id) REFERENCES users(org_id, id)
);

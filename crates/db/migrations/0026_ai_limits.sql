-- AI is disabled for every organisation until a joint settings approval.
CREATE OR REPLACE VIEW setting_definitions (key,label,unit,default_value,minimum,maximum) AS VALUES
    ('session_days','세션 무활동 만료','일',30,1,365),
    ('login_attempts','로그인 실패 한도','회',5,1,20),
    ('lock_minutes','로그인 잠금 시간','분',15,1,1440),
    ('ai_cloud_enabled','클라우드 AI 사용 (0 끔 · 1 켬)','',0,0,1),
    ('ai_monthly_won','클라우드 AI 월 상한','원',30000,0,2147483647),
    ('ai_personal_percent','개인별 월 상한 비율','%',20,0,100);

ALTER TABLE setting_proposals DROP CONSTRAINT setting_proposals_key_check,
    ADD CHECK (key IN ('session_days','login_attempts','lock_minutes',
                       'ai_cloud_enabled','ai_monthly_won','ai_personal_percent'));

-- The original hold stays visible on an interrupted request with unknown billing.
ALTER TABLE ai_usage ADD COLUMN reserved_won bigint NOT NULL DEFAULT 0
    CHECK (reserved_won >= 0 AND (provider <> 'ollama' OR reserved_won = 0));

CREATE FUNCTION ai_month(tenant uuid, at_time timestamptz)
RETURNS TABLE (member_id uuid, spent bigint, held bigint, input_count bigint, output_count bigint)
LANGUAGE sql STABLE AS $$
    WITH m AS (SELECT date_trunc('month', at_time AT TIME ZONE 'Asia/Seoul') AS first_day)
    SELECT created_by,coalesce(sum(cost_won),0)::bigint,
           coalesce(sum(reserved_won) FILTER (WHERE state <> 'completed'),0)::bigint,
           coalesce(sum(input_tokens),0)::bigint,coalesce(sum(output_tokens),0)::bigint
    FROM ai_usage, m
    WHERE org_id=tenant AND provider <> 'ollama'
      AND created_at >= (m.first_day AT TIME ZONE 'Asia/Seoul')
      AND created_at < ((m.first_day + interval '1 month') AT TIME ZONE 'Asia/Seoul')
    GROUP BY created_by
$$;

CREATE FUNCTION ai_limits(tenant uuid)
RETURNS TABLE (enabled boolean, organisation bigint, personal bigint)
LANGUAGE sql STABLE AS $$
    SELECT council_setting(tenant,'ai_cloud_enabled')=1, cap,
           cap * council_setting(tenant,'ai_personal_percent') / 100
    FROM (SELECT council_setting(tenant,'ai_monthly_won')::bigint AS cap) limits
$$;

-- Each example has an author who can write in that room. Files are metadata
-- only. Official records are projections, with no actual ledger or payments.
WITH sample(room, author, message, filename) AS (
    VALUES
    ('전체 광장', 'president', '이번 체육대회 준비 상황은 공식 기록에서 확인해 주세요.', '체육대회 준비 일정.pdf'),
    ('임원실', 'vice', '운동장 사용 신청과 행사 예산을 함께 검토해 주세요.', '임원 회의 안건.txt'),
    ('회계실', 'finance1', '각 부서는 대여 물품과 예상 비용을 정리해 주세요.', '물품 대여 견적서.pdf'),
    ('총무부', 'finance2', '물품별 예산을 확인하고 견적서를 모아 주세요.', '물품 견적 비교표.xlsx'),
    ('기획부', 'planning1', '개회식 순서와 종목별 진행 시간을 확인해 주세요.', '체육대회 진행표.pdf'),
    ('홍보부', 'pr1', '참가 신청 안내문에 들어갈 문구를 검토해 주세요.', '체육대회 포스터 시안.png'),
    ('체육부', 'sports1', '운동장 답사 때 필요한 장비를 확인합시다.', '운동장 배치도.pdf')
), authors AS (
    SELECT r.id AS room_id, u.id AS user_id, s.room, s.message, s.filename
    FROM sample s
    JOIN rooms r ON r.org_id=$1 AND r.term_id=$2 AND r.name=s.room
    JOIN users u ON u.org_id=r.org_id AND u.email=s.author || '@example.test'
), posted AS (
    INSERT INTO messages(org_id,term_id,room_id,created_by)
    SELECT $1,$2,room_id,user_id FROM authors
    RETURNING room_id,id
), versions AS (
    INSERT INTO message_versions(org_id,term_id,message_id,version,body,request_key,created_by)
    SELECT $1,$2,p.id,1,a.message,'seed-' || p.id,a.user_id
    FROM posted p JOIN authors a USING (room_id) RETURNING message_id
), attachments AS (
    INSERT INTO files(org_id,term_id,room_id,name,created_by)
    SELECT $1,$2,room_id,filename,user_id FROM authors RETURNING id
), public_sample(room, kind, status, title, body) AS (
    VALUES
    ('홍보부', 'document', 'InReview', '체육대회 홍보 계획안', '교내 게시판과 학과 소식지에 참가 신청 일정을 함께 공지합니다.'),
    ('회계실', 'ledger', 'Posted', '체육대회 물품비 예시 장부', '시험용 기록입니다. 예시 지출은 번호표 인쇄비 10,000원이며 실제 거래는 없습니다.'),
    ('기획부', 'minutes', 'Confirmed', '체육대회 준비 회의록', '오전에는 단체 종목을 진행하고 오후에는 학년별 경기를 진행하기로 했습니다.'),
    ('체육부', 'report', 'Reported', '체육대회 운동장 점검 보고', '운동장 사용 가능 여부를 확인했습니다. 경기 전 안전 표지를 설치할 예정입니다.')
), records AS (
    INSERT INTO record_versions(org_id,term_id,room_id,kind,status,title,body,published_at,created_by)
    SELECT $1,$2,a.room_id,p.kind,p.status,p.title,p.body,now(),a.user_id
    FROM public_sample p JOIN authors a USING (room) RETURNING id
)
SELECT (SELECT count(*) FROM versions), (SELECT count(*) FROM attachments), (SELECT count(*) FROM records);

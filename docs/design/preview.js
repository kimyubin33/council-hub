// Standalone, offline storyboard. All profiles and transactions below are fictional.
// UI transitions are temporary. No credentials, persistence, API or product code.
(() => {
'use strict';
const byId = id => document.getElementById(id);
const escapeText = text => String(text).replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;').replaceAll('"','&quot;');
const paths = {
  home:'M3 4.5Q3 3 4.5 3H10v8H3z M14 3h5.5Q21 3 21 4.5V8h-7z M3 15h7v6H4.5Q3 21 3 19.5z M14 12h7v7.5q0 1.5-1.5 1.5H14z',
  approvals:'M8 5H5a1 1 0 0 0-1 1v14a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1V6a1 1 0 0 0-1-1h-3 M9 3h6q1 0 1 1v3H8V4q0-1 1-1z M8 14l3 3 5-6',
  rooms:'M4 17.5A9 9 0 0 1 2.5 12a9.5 8.8 0 1 1 9.5 8.8q-2.1 0-4-.9L3 21z M8 12h.2 M12 12h.2 M16 12h.2',
  calendar:'M4 5h16q1 0 1 1v14q0 1-1 1H4q-1 0-1-1V6q0-1 1-1z M7 3v4m10-4v4 M3 10h18 M7.5 14h1m3 0h1m3 0h1M7.5 17.5h1m3 0h1',
  budget:'M20 8H5a2.5 2.5 0 0 1 0-5h13v5M2.5 5.5V18a3 3 0 0 0 3 3H20V8M21 12h-5a2.5 2.5 0 1 0 0 5h5z',
  rules:'M3 4q4-1 9 2 5-3 9-2v15q-5-1-9 2-5-3-9-2z M12 6v15',
  bell:'M5 11q0-7 7-7t7 7v3l2 4H3l2-4z M10 21q2 1.5 4 0M12 2v2',
  search:'M18.5 10.5a8 8 0 1 1-16 0 8 8 0 0 1 16 0zM16 16l5.5 5.5',
  archive:'M3 4h18v5H3z M5 9v11h14V9 M10 13h4',
  down:'M6 9l6 6 6-6', right:'M9 6l6 6-6 6', arrow:'M4 12h16m-6-6 6 6-6 6',
  check:'M4 12l5 5L20 6', close:'M6 6l12 12M18 6 6 18',
  paper:'M14 2.5H6a1 1 0 0 0-1 1v17a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V8zM14 3v5h5M9 12h6m-6 4h6',
  money:'M3 7l4 11 5-11 5 11 4-11M2 12h20',
  receipt:'M5 21V3l3 1.6L12 3l4 1.6L19 3v18l-3-1.6-4 1.6-4-1.6z M9 9h6m-6 4h6',
  report:'M3 20h18M5 16v-4m7 4V8m7 8V4',
  clock:'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0 M12 6v6l4 2',
  tasks:'M3 6l2 2 4-4M12 6h9M3 13l2 2 4-4m3 2h9M3 20h6m3 0h9',
  lock:'M5 10h14v11H5zM8 10V7a4 4 0 1 1 8 0v3M12 14v3',
  hash:'M5 9h16M3 15h16M10 3 7 21M17 3l-3 18',
  help:'M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0M9 9a3 3 0 1 1 5 2.3Q12 13 12 14m0 3h.1',
  send:'M3 11 21 3l-7 18-3-7zM11 14 21 3',
  chart:'M10 3a9 9 0 1 0 11 11H10zM14 2v8h8a9 9 0 0 0-8-8z',
  pin:'M19 10q0 5-7 12-7-7-7-12a7 7 0 1 1 14 0ZM15 10a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z'
};
const icon = key => `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${paths[key]}"/></svg>`;
const won = n => n.toLocaleString('ko-KR')+'원';
const depts = ['기획부','홍보부','체육부','총무부'];
const full = ['전체 광장','임원실','회계실',...depts,'겨울 학술제'];
const users = [
  {role:'학회장',name:'이서윤',rooms:full,write:['전체 광장','임원실',...depts,'겨울 학술제']},
  {role:'부학회장',name:'김도현',rooms:full,write:['전체 광장','임원실',...depts,'겨울 학술제']},
  {role:'기획부장',name:'박지우',rooms:['전체 광장','기획부','겨울 학술제'],write:['전체 광장','기획부','겨울 학술제'],dept:'기획부'},
  {role:'총무부장',name:'정하린',rooms:['전체 광장','임원실','회계실','총무부'],write:['전체 광장','임원실','회계실','총무부'],dept:'총무부'},
  {role:'감사',name:'강민재',rooms:full,write:[]}
];
const pages = { home:'현황', approvals:'결재', rooms:'방', calendar:'일정', budget:'회계', rules:'규율' };
const kinds = {'서류':'paper','장부':'receipt','회의록':'rules','보고':'report'};
const records = [
  {id:8,kind:'서류',title:'겨울 학술제 안내물 제작',dept:'홍보부',who:'최유진',date:16,due:'오늘 16:00',amount:180000,body:'행사 안내 포스터 60부와 안내판 2개를 제작합니다.',note:'포스터 60부 × 2,000원, 입구 안내판 2개 × 30,000원',review:[0,1],signed:[]},
  {id:9,kind:'서류',title:'신입생 오리엔테이션 운영안',dept:'기획부',who:'박지우',date:17,due:'내일 11:00',body:'신입생에게 전공 수업과 동아리를 소개하고, 재학생과의 소그룹 만남을 진행합니다.',note:'학생회관 대강당 · 2027년 2월 19일 오후 2시',review:[0,1],signed:[1]},
  {id:10,kind:'서류',title:'동계 체육 행사 대관료',dept:'체육부',who:'이준호',date:18,due:'12월 21일',amount:250000,body:'동계 체육 행사를 위해 실내 체육관을 다섯 시간 대관합니다.',note:'실내 체육관 5시간 × 50,000원',review:[0,1],signed:[]},
  {id:11,kind:'서류',title:'학기 말 간담회 진행안',dept:'기획부',who:'이서윤',date:18,due:'12월 21일',body:'한 학기 동안 접수된 건의 사항을 공유하고 다음 학기 운영안을 논의합니다.',note:'학회장 제출 · 부학회장과 기획부장 한 명의 승인이 필요합니다.',review:[1,2],signed:[]},
  {id:12,kind:'장부',title:'학술제 자료집 인쇄비',dept:'기획부',who:'정하린',date:18,amount:320000,body:'학술제 발표 자료집 80부 인쇄비를 집행했습니다.',note:'증빙 2026-0147 · 행사비 · 원본 확인 완료'},
  {id:13,kind:'보고',title:'학과 사무실 대관 협의 결과',dept:'체육부',who:'김도현 · 이준호',date:17,body:'체육관 예약 가능 시간을 확인했습니다. 대관 확정 후 시설 담당자에게 참가 인원을 전달합니다.',note:'보고자 2명 확인 완료'},
  {id:14,kind:'회의록',title:'12월 정기 회의록',dept:'총무부',who:'정하린',date:16,body:'학기 말 결산 점검 일정과 증빙철 인수인계 담당자를 확정했습니다.',note:'참석 9명 · 찬성 8명 · 기권 1명'},
  {id:15,kind:'서류',title:'학술제 발표 자료집 인쇄',dept:'기획부',who:'박지우',date:15,amount:320000,body:'발표 자료집을 80부 인쇄합니다. 참여자와 진행 스태프에게 배포합니다.',note:'80부 × 4,000원',review:[0,1],signed:[0,1]},
  {id:16,kind:'장부',title:'홍보 부스 현수막 제작비',dept:'홍보부',who:'정하린',date:14,amount:120000,body:'겨울 학술제 홍보 부스의 현수막 2개를 제작했습니다.',note:'증빙 2026-0146 · 홍보비 · 원본 확인 완료'}
];

const budget = [
  ['기획부', 4000000, 2800000, 200000],
  ['홍보부', 2000000, 1100000, 200000],
  ['체육부', 2500000, 1500000, 150000],
  ['총무부', 1500000, 800000, 50000]
];
const events = [
  [14,'17:00','행사 담당자 회의','학생회실'],[15,'14:00','학술제 발표 순서 확정','전체 광장'],
  [16,'18:00','12월 정기 회의','학생회실'],[17,'13:00','학과 사무실 방문','학과 사무실'],
  [18,'16:00','학술제 자료집 수령','학생회실'],[19,'11:00','학술제 최종 점검','학생회관 302호'],
  [19,'16:00','행사 물품 수령','학생회실'],[19,'18:30','2학기 결산 준비 회의','전체 광장'],
  [20,'23:59','주간 점검 마감','전체 광장'],[21,'14:00','동계 행사 시설 답사','체육관'],[23,'10:00','겨울 학술제','학생회관 대강당'],
  [28,'13:00','증빙철 정리','학생회실'],[30,'18:00','정기 회의','전체 광장']
];
const tasks = [
  ['학술제 진행 순서 확인','오늘','박지우',2],
  ['학기 말 결산 자료 검토','내일','정하린',3],
  ['동계 행사 일정 공유','12.21','이준호',1],
  ['간담회 장소 예약','12.22','김도현',1]
];
const greetings = {
  '전체 광장':['이번 주 결산 준비 회의는 오늘 오후 6시 30분에 시작합니다.','학술제 최종 점검 목록을 회의 전에 공유할게요.'],
  '기획부':['발표 자료집 80부를 수령했어요.','발표자 명단과 진행 순서를 한 번 더 확인할게요.'],
  '홍보부':['포스터 시안이 확정됐어요.','결재가 끝나면 인쇄 일정을 잡겠습니다.'],
  '임원실':['오늘 결산 준비 회의의 안건을 정리했습니다.','지난 회의에서 정한 일부터 확인해요.'],
  '체육부':['체육관 답사 인원은 두 명입니다.','월요일 오후 2시에 정문에서 만나요.'],
  '회계실':['12월 증빙을 확인하고 있어요.','확인한 원본은 번호 순서대로 보관할게요.'],
  '총무부':['학술제 자료집 인쇄비를 장부에 반영했습니다.','이번 주 증빙철 번호도 대조하겠습니다.'],
  '겨울 학술제':['입구 안내판 위치를 확인해 주세요.','강당과 1층 출입구 앞에 하나씩 배치해요.']
};
const messages = {};
const completed = users.map(()=>new Set());
let user = 0, page='home', day=19, room='전체 광장', kind='전체', dept='전체', query='', tab='내 차례', ruleTab='전체';
const profile = () => users[user];
const status = d => d.rejected?'반려':d.review?(d.signed.length===2?'통과':'검토 중'):'확정';
const myTurn = d => status(d)==='검토 중' && d.review.includes(user) && !d.signed.includes(user);
const queue = () => records.filter(myTurn);
const nameplate = i => `<span class="avatar a${i}">${users[i].name.slice(1)}</span>`;
const btn = (key,title) => `<button data-act="${key}" class="circle" aria-label="${title}" title="${title}">${icon(key)}</button>`;
function renderNavigation(){
  byId('nav').innerHTML = Object.entries(pages).filter(([p])=>user!==4||p!=='approvals').map(([p,label])=>
    `<button data-page="${p}" ${p===page?'aria-current="page"':''}>${icon(p)}${label}${p==='approvals'&&queue().length?`<b>${queue().length}</b>`:''}</button>`).join('');
  byId('foot').innerHTML = btn('bell','알림')+`<button data-act="profile" aria-label="예시 계정 전환">${nameplate(user)}</button>`;
  byId('top').innerHTML = `<div class="organization">학생회 업무실 <span>2026년 2학기</span></div>
    <div class="tools"><button class="tool" data-page="records">${icon('archive')}공식 기록</button>
    <button class="tool" data-act="search" title="공식 기록 검색" aria-label="공식 기록 검색">${icon('search')}<kbd>Ctrl K</kbd></button>
    ${btn('help','시안 사용법')}
    <button class="user" data-act="profile" aria-label="예시 계정 전환, 현재 ${profile().role}"><span class="demo">시안</span>${profile().name} <small>${profile().role}</small>${icon('down')}</button></div>`;
}
const heading = (s,p) => `<div class="heading"><h2>${s}</h2>${p?`<button data-page="${p}" aria-label="${s.split('<')[0].trim()} 전체 보기">전체 보기 ${icon('right')}</button>`:''}</div>`;
const blank = s => `<p class="empty">${s}</p>`;
const badge = d => `<span class="tag ${d.rejected?'red':status(d)==='검토 중'?'blue':'green'}">${status(d)}</span>`;
function row(d,mode='records'){
  const pending = mode==='queue';
  const isDoc = d.kind==='서류';
  const mainTitle = isDoc ? (d.amount?'지출 결의서':'기획서') : d.kind;
  const cost = d.amount ? (d.kind==='장부'?'−':'')+won(d.amount):'';
  return `<button class="row ${mode}" data-doc="${d.id}" data-mode="${mode}">
    <span class="square ${d.amount?'cash':''}">${icon(isDoc&&d.amount?'receipt':kinds[d.kind])}</span>
    <span class="row-title"><strong>${d.title}</strong><small>${mainTitle} · ${d.dept} · ${d.who}</small></span>
    <span class="value">${cost}</span>
    ${pending?`<span class="due ${d.id===8?'amber':''}">${d.due}</span>`:`<span class="stamp">12.${d.date}</span>${badge(d)}`}${icon('right')}</button>`;
}
function agenda(){
  const list = events.filter(x=>x[0]===day);
  return `<div class="agenda">${list.map(x=>`<button data-event="${events.indexOf(x)}"><time>${x[1]}</time><i></i><span>${x[2]}</span></button>`).join('')||blank('등록된 일정이 없습니다.')}</div>`;
}
const days=['월','화','수','목','금','토','일'];
function week(){
  return `<div class="week">${days.map((w,i)=>`<button data-day="${14+i}" aria-pressed="${day===14+i}"><small>${w}</small><b>${14+i}</b></button>`).join('')}</div>${agenda()}`;
}
function taskList(){
  const done = completed[user];
  return `<div class="todos">${tasks.map(([t,d,backup,weight],i)=>`<label><input type="checkbox" data-task="${i}" ${done.has(i)?'checked':''}><span>${t}${page==='calendar'?`<small>부담당 ${backup} · 무게 ${weight}</small>`:''}</span><small>${d}</small></label>`).join('')}</div>`;
}
function figures(){
  return budget.filter(row=>user!==2||row[0]===profile().dept).map(([label,max,paid,hold])=>{
    const added=records.filter(r=>r.dept===label && r.review && r.signed.length===2 && r.amount && r.id!==15).reduce((a,b)=>a+b.amount,0);
    return [label,max,paid,hold+added];
  });
}
function bars(){
  const rows=figures();
  const paid=rows.reduce((sum,x)=>sum+x[2],0), max=rows.reduce((sum,x)=>sum+x[1],0);
  const percent=Math.round(paid*100/max);
  return `<div class="finance"><div class="dial" style="--percent:${percent}%"><span><b>${percent}<em>%</em></b><small>집행률</small></span></div>
    <div class="barlist">${rows.map(([label,m,p,h])=>`<div class="bar"><span>${label}</span><div class="track" title="집행 ${won(p)} · 결의 중 ${won(h)}"><i style="width:${100*p/m}%"></i><i class="held" style="width:${100*h/m}%"></i></div><strong>${Math.round(p*100/m)}%</strong></div>`).join('')}
    <div class="legend"><span>집행</span><span>결의 중</span><span>잔액</span></div></div></div>`;
}

function home(){
  const review = user!==4 && user!==3;
  const count = queue().length;
  const recent = [...records].sort((a,b)=>b.date-a.date);
  return `<section class="hero"><div><span>2026년 12월 19일 토요일</span>
    <h1>${profile().name}님, 안녕하세요</h1>
    <p>${count?`검토할 서류 <b>${count}건</b>과 오늘 일정 <b>3건</b>이 있어요.`:'오늘 일정 <b>3건</b>과 최근 공식 기록을 확인하세요.'}</p></div></section>
    <div class="dashboard">
    <article class="wide">${review?heading('내 차례 결재 <span class="counter">'+count+'</span>','approvals')+(queue().map(d=>row(d,'queue')).join('')||blank('검토를 기다리는 서류가 없습니다.')):heading('최근 공식 기록','records')+recent.slice(0,3).map(d=>row(d)).join('')}</article>
    <article>${heading('이번 주 일정','calendar')}${week()}</article>
    <article class="wide">${heading(user===2?'기획부 예산 집행 현황':'예산 집행 현황','budget')}${bars()}</article>
    <article>${user===4?heading('열람할 기록')+Object.keys(kinds).map(k=>`<button class="linebutton" data-kind="${k}">${icon(kinds[k])}${k}${icon('right')}</button>`).join(''):heading('내 할 일 <small id="total">'+completed[user].size+' / 4</small>','calendar')+taskList()}</article>
    ${review?`<article class="all">${heading('최근 공식 기록','records')}${recent.slice(0,4).map(d=>row(d)).join('')}</article>`:''}
    </div>`;
}
const title = (text,extra='')=>`<div class="page-title"><h1>${text}</h1>${extra}</div>`;
const chips = (items,key,value)=>`<div class="tabs">${items.map(item=>`<button data-${key}="${item}" aria-pressed="${item===value}">${item}</button>`).join('')}</div>`;
function approvalList(){
  const ds=records.filter(d=>d.review && (tab==='내 차례'?myTurn(d):tab==='내가 올린 것'?d.who===profile().name:status(d)===(tab==='진행 중'?'검토 중':tab)));
  return title('결재함')+chips(['내 차례','진행 중','통과','반려','내가 올린 것'],'tab',tab)+
    `<article>${heading(tab+' <span class="counter">'+ds.length+'</span>')}${ds.map(d=>row(d,tab==='내 차례'?'queue':'review')).join('')||blank('해당하는 서류가 없습니다.')}</article>`;
}
function archive(){
  return title('공식 기록','<span class="tag">'+icon('lock')+'구성원 열람</span>')+
    `<div class="filters"><label>${icon('search')}<input id="q" type="search" placeholder="제목, 작성자, 부서 검색" aria-label="공식 기록 검색" value="${escapeText(query)}"></label>
    <select aria-label="부서" id="dept">${['전체',...depts].map(x=>`<option value="${x}" ${dept===x?'selected':''}>${x==='전체'?'전체 부서':x}</option>`).join('')}</select></div>
    ${chips(['전체',...Object.keys(kinds)],'kind',kind)}<article id="results">${results()}</article>`;
}
function results(){
  const ds=records.filter(d=>(dept==='전체'||d.dept===dept)&&(kind==='전체'||kind===d.kind)&&[d.title,d.who,d.dept].join(' ').includes(query.trim())).sort((a,b)=>b.date-a.date);
  return heading('기록 <span class="counter">'+ds.length+'</span>')+(ds.map(d=>row(d)).join('')||blank('조건에 맞는 기록이 없습니다. <button class="pill" data-page="records">조건 초기화</button>'));
}
function accounting(){
  const rows=figures();
  const sum = i=>rows.reduce((a,b)=>a+b[i],0);
  const m=sum(1), p=sum(2), h=sum(3);
  return title('회계',`<button class="pill" data-kind="장부">${icon('rules')}전체 장부</button>`)+
    `<div class="totals">${[['배정액',m],['집행액',p],['결의 중',h],['잔액',m-p-h]].map(([l,n])=>`<article><small>${l}</small><strong>${won(n)}</strong></article>`).join('')}</div>
    <article>${heading('2학기 예산 집행 현황')}${bars()}
    <div class="tablewrap"><table><thead><tr><th>부서</th><th>배정액</th><th>집행액</th><th>결의 중</th><th>잔액</th></tr></thead><tbody>
    ${rows.map(([l,a,b,c])=>`<tr><td>${l}</td><td>${won(a)}</td><td>${won(b)}</td><td>${won(c)}</td><td>${won(a-b-c)}</td></tr>`).join('')}</tbody></table></div></article>
    <article class="spaced">${heading('최근 장부 기록')}${records.filter(d=>d.kind==='장부').map(d=>row(d)).join('')}</article>`;
}
function calendar(){
  return title('일정')+`<div class="columns"><article>${heading('2026년 12월')}<div class="month">${days.map(d=>'<small>'+d+'</small>').join('')}<span></span>
  ${Array.from({length:31},(_,i)=>`<button data-day="${i+1}" aria-pressed="${i+1===day}">${i+1}${events.some(e=>e[0]===i+1)?'<i></i>':''}</button>`).join('')}</div></article>
  <div><article>${heading('12월 '+day+'일 일정')}${agenda()}</article>
  ${user===4?'':`<article class="spaced">${heading('내 할 일')}${taskList()}</article>`}</div></div>`;
}

function rooms(){
  const canWrite=profile().write.includes(room);
  const roomEntries=greetings[room].map((text,i)=>({name:['진행 담당','기록 담당'][i],text,time:['09:10','09:18'][i]})).concat(messages[room]||[]);
  return `<div class="workspace"><section class="rooms"><button class="pill" data-page="records">${icon('archive')}공식 기록${icon('right')}</button>
   <h2>참여 공간</h2>${profile().rooms.map(r=>`<button data-room="${r}" aria-pressed="${r===room}">${icon('hash')}${r}</button>`).join('')}</section>
   <article class="chat">${heading(room+' <small>대화</small>')}
     <div class="history"><div class="date">12월 19일 토요일</div>
     ${roomEntries.map(m=>`<div class="message"><span class="avatar">${m.name[0]}</span><div><strong>${m.name}</strong><small>${m.time}</small><p>${escapeText(m.text)}</p></div></div>`).join('')}</div>
     ${depts.includes(room)?`<button class="linebutton" data-archive="${room}">${icon('archive')}${room} 공식 기록${icon('right')}</button>`:''}
     ${canWrite?`<form id="composer"><input required maxlength="300" autocomplete="off" aria-label="예시 메시지" placeholder="시안에만 표시되는 메시지"><button class="circle" aria-label="메시지 남기기">${icon('send')}</button></form>`:'<p class="hint">'+icon('lock')+'읽기 전용</p>'}
   </article></div>`;
}
function rules(){
  return title('운영 규율','<span class="tag amber">v0.1 초안 · 의결 전</span>')+
    '<div class="filters"><label>'+icon('search')+'<input type="search" id="rule-query" placeholder="조항 번호, 제목, 내용 검색" aria-label="규율 검색" value="'+escapeText(query)+'"></label></div>'+
    chips(['전체','헌장','세칙','부칙'],'ruletab',ruleTab)+
    `<div id="rule-list">${ruleList()}</div>`;
}
function ruleList(){
  return articles.filter(([type,label,body])=>(ruleTab==='전체'||ruleTab===type)&&(type+' '+label+' '+body).includes(query.trim()))
    .map(([type,label,body])=>`<details><summary><small>${type}</small>${escapeText(label)}${icon('down')}</summary><div class="clause">${clause(body)}</div></details>`).join('')||blank('해당 조항을 찾지 못했습니다.');
}
function clause(body){
  const format=s=>escapeText(s).replace(/\*\*([^*]+)\*\*/g,'<strong>$1</strong>');
  return body.split('\n\n').map(part=>{
    if(!part.startsWith('|'))return format(part);
    const rows=part.split('\n').filter(line=>!/^\|[-| ]+\|$/.test(line));
    return '<div class="tablewrap"><table>'+rows.map((line,i)=>{
      const tag=i?'td':'th';
      return '<tr>'+line.slice(1,-1).split('|').map(cell=>`<${tag}>${format(cell.trim())}</${tag}>`).join('')+'</tr>';
    }).join('')+'</table></div>';
  }).join('\n\n');
}
const views={home,approvals:approvalList,rooms,calendar,budget:accounting,rules,records:archive};
const panel=byId('panel'), popup=byId('popup');
function go(to,reset=true){
  if(popup.open) popup.close();
  if(panel.open) panel.close();
  const screen=byId('screen');
  if(reset){
    day=19; query=''; dept='전체'; kind='전체'; tab='내 차례'; ruleTab='전체';
    if(to==='approvals' && !queue().length) tab='진행 중';
  }
  page=to;
  renderNavigation();
  screen.innerHTML='<div class="content">'+views[to]()+'</div>';
  if(reset){screen.scrollTop=0;screen.focus({preventScroll:true})}
}
function dialog(box,title,body){
  const id=box===popup?'popup-title':'detail-title';
  box.innerHTML=`<div class="dialog-head"><h2 id="${id}">${title}</h2><button class="circle" data-act="close" aria-label="닫기">${icon('close')}</button></div>${body}`;
  if(!box.open)box.showModal();
}
function showProfile(){
  dialog(popup,'예시 계정 전환',`<p>다른 직책에서 같은 업무가 어떻게 보이는지 확인하세요.</p>${users.map((p,i)=>`<button class="linebutton" data-user="${i}">${nameplate(i)}${p.name} <small>${p.role}</small>${user===i?icon('check'):''}</button>`).join('')}
  <button class="linebutton" data-act="login">${icon('lock')}로그인 화면 보기${icon('right')}</button>`);
}
function login(secondStep=false){
  const twoFactor=[0,1,3].includes(user);
  const fields=secondStep?
    '<label>인증 앱 코드<input readonly value="123 456"></label>':
    `<label>이메일<input readonly value="member${user+1}@example.invalid"></label>
     <label>비밀번호<input readonly value="••••••••••••"></label>`;
  dialog(popup,secondStep?'2단계 인증':'학생회 업무실',`<div class="login">
    <p>${profile().name} · ${profile().role} 예시 계정</p>${fields}
    <button class="pill primary" ${!secondStep&&twoFactor?'data-act="totp"':`data-user="${user}"`}>${secondStep?'인증하기':'로그인'}</button>
    <small>시안에서는 예시 값만 사용합니다. 가입은 초대 링크로 진행합니다.</small></div>`);
}
function detail(id,mode){
  const d=records.find(item=>item.id===id);
  const review=mode!=='records';
  const amount=d.amount?`<div class="amount"><small>${d.kind==='장부'?'지출 금액':'결의 금액'}</small><strong>${won(d.amount)}</strong></div>`:'';
  let actions='';
  let impact='';
  if(review && myTurn(d)){
    if(d.amount){
      const [,max,paid,held]=figures().find(r=>r[0]===d.dept);
      const current=max-paid-held;
      impact=`<h3>예산 영향</h3><small>${d.dept}의 가용액 · 통과 후</small><p>${won(current)} → ${won(current-d.amount)}</p>`;
    }
    actions=`<div class="decide"><button class="pill danger" data-reject="${id}">반려</button><button class="pill primary" data-approve="${id}">${icon('check')}승인</button></div>`;
  }else if(!review){
    actions=`<p class="hint">${icon('lock')}공식 기록 · 읽기 전용</p>
      ${profile().rooms.includes(d.dept)?`<button class="linebutton" data-room="${d.dept}">${icon('rooms')}${d.dept} 방 열기${icon('right')}</button>`:''}
      ${myTurn(d)?`<button class="linebutton" data-review="${id}">${icon('approvals')}결재함에서 검토${icon('right')}</button>`:''}`;
  }
  const steps=d.review?`<h3>결재 현황</h3>${d.review.map(i=>`<div class="step">${nameplate(i)}<span>${users[i].role} · ${users[i].name}</span>${d.rejected?.by===i?'<small class="red">반려</small>':d.signed.includes(i)?'<small class="green">승인</small>':'<small>대기</small>'}</div>`).join('')}`:'';
  dialog(panel,review?'서류 검토':'공식 기록',`<div class="detail"><div class="eyebrow">${d.kind} ${d.review?'· v1':''}${badge(d)}</div>
    <h1>${d.title}</h1><small>${d.dept} · ${d.who} · 2026-12-${d.date}</small>
    <p>${d.body}</p><p class="sub">${d.note}</p>${amount}${steps}${impact}
    ${d.rejected&&review&&(d.who===profile().name||d.review.includes(user))?`<h3>반려 사유</h3><p>${escapeText(d.rejected.reason)}</p>`:''}</div>${actions}`);
}

function decision(id,reject){
  const d=records.find(item=>item.id===id);
  const impact = d.amount?' 통과 시 '+won(d.amount)+'이 예산에서 묶입니다.':'';
  dialog(popup,reject?'반려 사유':'승인 확인',`<h3>${d.title}</h3><form id="decision" data-id="${id}">
    ${reject?'<textarea id="reason" aria-label="반려 사유" placeholder="수정할 내용을 10자 이상 적어 주세요." maxlength="500" required autofocus></textarea><small class="red" id="error"></small>':`<p>승인 후에는 취소할 수 없습니다.${impact}</p>`}
    <div class="decide"><button class="pill" type="button" data-act="close">취소</button>
    <button class="pill ${reject?'danger':'primary'}">${reject?'반려':'승인'}</button></div></form>`);
}
let timer;
function notify(text){
  clearTimeout(timer);
  const n=byId('notice');
  n.textContent=text;
  n.classList.add('on');
  timer=setTimeout(()=>n.classList.remove('on'),3600);
}
function search(){go('records');byId('q').focus()}
function handleAction(action,b){
  switch(action){
    case 'close': b.closest('dialog').close(); break;
    case 'profile':showProfile(); break;
    case 'login':login(); break;
    case 'totp':login(true); break;
    case 'search': search();break;
    case 'help':dialog(popup,'화면 시안 안내','<p>가상 자료로 2026년 12월 19일의 업무를 살펴볼 수 있습니다. 새로 고침하면 모든 변경이 초기화됩니다.</p><p>오른쪽 위의 이름을 눌러 계정을 바꾸세요. 기획부장으로 홍보부 기록을 읽거나 학회장과 부학회장으로 같은 서류를 검토해 보세요.</p><p>Ctrl K로 공식 기록을 검색하고 Esc로 상세 창을 닫습니다.</p>');break;
    case 'bell':dialog(popup,'알림',queue().map(d=>row(d,'queue')).join('')+'<button class="linebutton" data-event="7">'+icon('calendar')+'오늘 18:30 결산 준비 회의'+icon('right')+'</button>');break;
  }
}
document.addEventListener('click',e=>{
  const b=e.target.closest('button');
  if(!b) return;
  const d=b.dataset;
  if(d.page)go(d.page);
  else if(d.act)handleAction(d.act,b);
  else if(d.user!=null){user=Number(d.user);room='전체 광장';byId('notice').classList.remove('on');go('home')}
  else if(d.day){day=Number(d.day);go(page,false)}
  else if(d.event!=null){
    const [date,t,what,place]=events[d.event];
    dialog(popup,'일정 상세',`<h3>${what}</h3><p class="hint">${icon('clock')}12월 ${date}일 · ${t}</p><p class="hint">${icon('pin')}${place}</p>`);
  }
  else if(d.room){room=d.room;go('rooms')}
  else if(d.archive){dept=d.archive;kind='전체';query='';go('records',false)}
  else if(d.kind){if(page!=='records'){dept='전체';query=''}kind=d.kind;go('records',false)}
  else if(d.tab){tab=d.tab;go('approvals',false)}
  else if(d.ruletab){ruleTab=d.ruletab;go('rules',false)}
  else if(d.doc){if(popup.open)popup.close();detail(Number(d.doc),d.mode)}
  else if(d.review){go('approvals');detail(Number(d.review),'review')}
  else if(d.approve||d.reject)decision(Number(d.approve||d.reject),!!d.reject);
});
document.addEventListener('input',e=>{
  if(e.target.id==='q'){query=e.target.value;byId('results').innerHTML=results()}
  if(e.target.id==='rule-query'){query=e.target.value;byId('rule-list').innerHTML=ruleList()}
});
document.addEventListener('change',e=>{
  const elt=e.target;
  if(elt.id==='dept'){dept=elt.value;byId('results').innerHTML=results()}
  if(elt.dataset.task!=null){
    const done=completed[user];
    if(elt.checked)done.add(Number(elt.dataset.task));else done.delete(Number(elt.dataset.task));
    if(byId('total'))byId('total').textContent=done.size+' / 4';
  }
});
document.addEventListener('submit',e=>{
  e.preventDefault();
  if(e.target.id==='composer'){
    const text=e.target.querySelector('input').value.trim();
    if(!text||!profile().write.includes(room))return;
    (messages[room] ||= []).push({name:profile().name,text,time:'방금'});
    go('rooms',false);document.querySelector('#composer input').focus();
    const h=document.querySelector('.history');h.scrollTop=h.scrollHeight;
  }
  if(e.target.id==='decision'){
    const d=records.find(item=>item.id===Number(e.target.dataset.id));
    const reason=byId('reason');
    if(!myTurn(d))return;
    if(reason){
      const clean=reason.value.trim().replace(/\s+/g,' ');
      if(Array.from(clean).length<10){byId('error').textContent='사유를 10자 이상 입력하세요.';reason.focus();return}
      d.rejected={by:user,reason:clean};
    }else d.signed.push(user);
    go(page,false);
    notify(reason?'서류를 반려했습니다.':d.signed.length===2?'두 사람이 승인하여 통과했습니다.':'승인했습니다. 한 명의 검토가 남았습니다.');
  }
});
document.addEventListener('keydown',e=>{
  if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='k'&&!panel.open&&!popup.open){e.preventDefault();search()}
});
go('home');
})();

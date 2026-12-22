use std::path::Path;
use std::process::Command;

fn run_git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("git command failed to spawn");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}

fn write(dir: &Path, rel: &str, content: &str) {
    let full = dir.join(rel);
    if let Some(p) = full.parent() {
        std::fs::create_dir_all(p).unwrap();
    }
    std::fs::write(full, content).unwrap();
}

#[test]
fn atlas_and_diff_with_sourcemaps_work_end_to_end() {
    let tmp = std::env::temp_dir().join(format!("archetype-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    run_git(&tmp, &["init", "-b", "main"]);
    run_git(&tmp, &["config", "user.email", "test@example.com"]);
    run_git(&tmp, &["config", "user.name", "Test"]);

    write(
        &tmp,
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"core/demo\"]\n",
    );
    write(
        &tmp,
        "core/demo/Cargo.toml",
        r#"[package]
name = "core-demo"
version = "0.1.0"
edition = "2024"

[dependencies]
es-entity = "0.24"
cala-ledger = "0.40"
core-holding = "0.1"
obix = "0.22"
effects = "0.1"
errlanes = "0.24"
"#,
    );

    write(
        &tmp,
        "core/demo/src/entity.rs",
        r#"
#[derive(EsEvent)]
#[es_event(id = "LoanId")]
pub enum LoanEvent {
    Initialized { id: LoanId, status: LoanStatus },
    Approved { status: LoanStatus },
}

#[derive(EsEntity)]
pub struct Loan {
    pub id: LoanId,
    pub status: LoanStatus,
    events: EntityEvents<LoanEvent>,
}

impl Loan {
    pub fn approve(&mut self) -> Result<Idempotent<()>, LoanNotPending> {
        idempotency_guard!(
            self.events.iter_all().rev(),
            already_applied: LoanEvent::Approved { .. }
        );
        if self.status != LoanStatus::Pending {
            return Err(LoanNotPending);
        }
        self.events.push(LoanEvent::Approved { status: LoanStatus::Approved });
        self.status = LoanStatus::Approved;
        Ok(Idempotent::Executed(()))
    }

    pub fn is_approved(&self) -> bool {
        self.status == LoanStatus::Approved
    }
}
"#,
    );

    write(
        &tmp,
        "core/demo/src/publisher.rs",
        r#"
impl LoanPublisher {
    pub async fn publish(&self, new_events: LastPersisted<'_, LoanEvent>) {
        let events = new_events.filter_map(|e| match &e.event {
            LoanEvent::Approved { .. } => Some(CoreLoanEvent::LoanApproved(e)),
            _ => None,
        });
        self.outbox.publish_all_persisted(op, events).await;
    }
}
"#,
    );

    write(
        &tmp,
        "core/demo/src/effects/disburse.rs",
        r#"
pub const DISBURSE_LOAN: &str = "command.demo.disburse-loan";

pub struct DisburseLoan;

impl Effect for DisburseLoan {
    const NAME: &'static str = DISBURSE_LOAN;
    type Capabilities = Caps<DbOnly>;
    type Args = LoanId;
    type Done = ();
    type Error = DemoFault;

    async fn run<S: OpSource>(&self, run: Run<'_, Self, S>, args: LoanId) {
        let tx = run.begin_transactional(async |op| Ok(op)).await?;
        Ok(tx.done(()))
    }
}

pub struct DisburseOnApprovalTrigger;

impl OutboxTrigger<E> for DisburseOnApprovalTrigger {
    type Args = LoanId;
    const SUBSCRIBER: &'static str = "outbox.demo.disburse-on-approval";

    fn from_event(&self, event: &PersistentOutboxEvent<E>) -> Option<LoanId> {
        let e = event.as_event::<CoreLoanEvent>()?;
        let CoreLoanEvent::LoanApproved(loan) = e else { return None; };
        Some(loan.id)
    }
}

pub fn init(jobs: &mut Jobs, outbox: &Outbox<E>) {
    let disburse = JobHost::new(jobs).register(DisburseLoan, JobConfig::default());
    OutboxTriggers::new(outbox, jobs).register(DisburseOnApprovalTrigger, &disburse);
}
"#,
    );

    write(
        &tmp,
        "core/demo/src/ledger.rs",
        r#"
purposes! {
    pub LoanReceivable: Debit, entity;
    pub LoanControl: Credit;
}

pub const RECORD_DISBURSAL: TemplateFamily<LoanAccounts> = TemplateFamily {
    code: "RECORD_DISBURSAL",
    description: "Disburse loan",
    entity_type: "Loan",
    legs: &[
        &LoanLeg { account: |a| a.receivable, direction: DebitOrCredit::Debit, layer: Layer::Settled },
        &LoanLeg { account: |a| a.control, direction: DebitOrCredit::Credit, layer: Layer::Settled },
    ],
};
"#,
    );

    write(
        &tmp,
        "core/demo/src/error.rs",
        r#"
#[derive(errlanes::Rejection)]
#[rejection(code = "LOAN_NOT_PENDING", description = "loan is not pending")]
pub struct LoanNotPending;
"#,
    );

    run_git(&tmp, &["add", "."]);
    run_git(&tmp, &["commit", "-m", "base domain"]);

    // Now make a semantic PR change: add a guard, a new event, a ledger layer change, and an escape hatch
    write(
        &tmp,
        "core/demo/src/entity.rs",
        r#"
#[derive(EsEvent)]
#[es_event(id = "LoanId")]
pub enum LoanEvent {
    Initialized { id: LoanId, status: LoanStatus },
    Approved { status: LoanStatus },
    Frozen { status: LoanStatus },
}

#[derive(EsEntity)]
pub struct Loan {
    pub id: LoanId,
    pub status: LoanStatus,
    events: EntityEvents<LoanEvent>,
}

impl Loan {
    pub fn approve(&mut self) -> Result<Idempotent<()>, LoanNotPending> {
        idempotency_guard!(
            self.events.iter_all().rev(),
            already_applied: LoanEvent::Approved { .. } | LoanEvent::Frozen { .. }
        );
        if self.status == LoanStatus::Frozen {
            return Err(LoanFrozen);
        }
        if self.status != LoanStatus::Pending {
            return Err(LoanNotPending);
        }
        self.events.push(LoanEvent::Approved { status: LoanStatus::Approved });
        self.status = LoanStatus::Approved;
        Ok(Idempotent::Executed(()))
    }

    pub fn is_approved(&self) -> bool {
        self.status == LoanStatus::Approved
    }
}
"#,
    );

    write(
        &tmp,
        "core/demo/src/ledger.rs",
        r#"
purposes! {
    pub LoanReceivable: Debit, entity;
    pub LoanControl: Credit;
}

pub const RECORD_DISBURSAL: TemplateFamily<LoanAccounts> = TemplateFamily {
    code: "RECORD_DISBURSAL",
    description: "Disburse loan",
    entity_type: "Loan",
    legs: &[
        &LoanLeg { account: |a| a.receivable, direction: DebitOrCredit::Debit, layer: Layer::Pending },
        &LoanLeg { account: |a| a.control, direction: DebitOrCredit::Credit, layer: Layer::Settled },
    ],
};
"#,
    );

    run_git(&tmp, &["add", "."]);
    run_git(&tmp, &["commit", "-m", "add freeze guard and pending leg"]);

    let bin = env!("CARGO_BIN_EXE_archetype");

    // 1. Test Atlas mode + sourcemap
    let atlas_out = tmp.join("atlas.archetype");
    let atlas_status = Command::new(bin)
        .arg(&tmp)
        .arg("-o")
        .arg(&atlas_out)
        .arg("--sourcemap")
        .status()
        .expect("run archetype atlas");
    assert!(atlas_status.success());

    let atlas_txt = std::fs::read_to_string(&atlas_out).unwrap();
    assert!(atlas_txt.contains("entity pub Loan (id: LoanId) events:LoanEvent"));
    assert!(atlas_txt.contains("reject LoanFrozen when self.status == LoanStatus::Frozen"));
    assert!(
        atlas_txt.contains("idempotent_if: LoanEvent::Approved { .. } | LoanEvent::Frozen { .. }")
    );
    assert!(atlas_txt.contains("ledger_template RECORD_DISBURSAL"));
    assert!(atlas_txt.contains("LoanReceivable: Debit, on_bs, entity"));
    assert!(
        atlas_txt
            .contains(r#"effect pub "command.demo.disburse-loan" (DisburseLoan) [host: JobHost"#)
    );
    assert!(atlas_txt.contains(r#"trigger "outbox.demo.disburse-on-approval" (DisburseOnApprovalTrigger) [persistent] -> effect "command.demo.disburse-loan""#));

    let sm_txt = std::fs::read_to_string(tmp.join("atlas.archetype.sourcemap")).unwrap();
    assert!(sm_txt.contains("entity:core-demo::Loan"));
    assert!(sm_txt.contains("core/demo/src/entity.rs"));

    // 2. Test Diff mode HEAD~1..HEAD + sourcemap
    let diff_out = tmp.join("diff.archetype");
    let diff_status = Command::new(bin)
        .arg("diff")
        .arg("HEAD~1..HEAD")
        .arg(&tmp)
        .arg("-o")
        .arg(&diff_out)
        .arg("--sourcemap")
        .status()
        .expect("run archetype diff");
    assert!(diff_status.success());

    let diff_txt = std::fs::read_to_string(&diff_out).unwrap();
    assert!(diff_txt.contains("+ variant Frozen"), "{diff_txt}");
    assert!(
        diff_txt.contains("+ reject LoanFrozen when self.status == LoanStatus::Frozen"),
        "{diff_txt}"
    );
    assert!(
        diff_txt.contains("~ [core-demo] template RECORD_DISBURSAL"),
        "{diff_txt}"
    );

    let diff_sm_txt = std::fs::read_to_string(tmp.join("diff.archetype.sourcemap")).unwrap();
    assert!(diff_sm_txt.contains("cmd:core-demo::Loan::approve"));
    assert!(diff_sm_txt.contains("ledger_template:core-demo::RECORD_DISBURSAL"));

    // 3. Test self-contained HTML output (Atlas + Diff)
    let atlas_html_out = tmp.join("atlas.html");
    let atlas_html_status = Command::new(bin)
        .arg(&tmp)
        .arg("-o")
        .arg(&atlas_html_out)
        .status()
        .expect("run archetype atlas html");
    assert!(atlas_html_status.success());
    let atlas_html = std::fs::read_to_string(&atlas_html_out).unwrap();
    assert!(atlas_html.contains("<!doctype html>") || atlas_html.contains("<!DOCTYPE html>"));
    assert!(atlas_html.contains(r#""mode":"atlas""#));
    assert!(atlas_html.contains("LoanFrozen"));
    assert!(!atlas_html.contains(
        r#"<script id="archetype-data" type="application/json">__ARCHETYPE_PAYLOAD__</script>"#
    ));

    let diff_html_out = tmp.join("diff.html");
    let diff_html_status = Command::new(bin)
        .arg("diff")
        .arg("HEAD~1..HEAD")
        .arg(&tmp)
        .arg("-o")
        .arg(&diff_html_out)
        .status()
        .expect("run archetype diff html");
    assert!(diff_html_status.success());
    let diff_html = std::fs::read_to_string(&diff_html_out).unwrap();
    assert!(diff_html.contains(r#""mode":"diff""#));
    assert!(diff_html.contains("RECORD_DISBURSAL"));

    let _ = std::fs::remove_dir_all(&tmp);
}

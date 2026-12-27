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
fn entity_only_atlas_and_diff_cover_all_ten_items_and_four_bug_fixes() {
    let tmp = std::env::temp_dir().join(format!("archetype-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    run_git(&tmp, &["init", "-b", "main"]);
    run_git(&tmp, &["config", "user.email", "test@example.com"]);
    run_git(&tmp, &["config", "user.name", "Test"]);

    write(
        &tmp,
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"core/credit\"]\n",
    );
    write(
        &tmp,
        "core/credit/Cargo.toml",
        r#"[package]
name = "core-credit"
version = "0.1.0"
edition = "2024"

[dependencies]
es-entity = "0.24"
cala-ledger = "0.40"
obix = "0.22"
effects = "0.1"
errlanes = "0.24"
"#,
    );

    // Non-entity artifacts (ledger, rejections, standalone effects) should NOT appear in output.
    write(
        &tmp,
        "core/credit/src/ledger.rs",
        r#"
purposes! {
    pub CreditReceivable: Debit, entity;
}

pub const RECORD_OVERDUE: TemplateFamily<CreditAccounts> = TemplateFamily {
    code: "RECORD_OVERDUE",
    description: "Record overdue",
    entity_type: "Obligation",
    legs: &[
        &CreditLeg { account: |a| a.receivable, direction: DebitOrCredit::Debit, layer: Layer::Settled },
    ],
};
"#,
    );

    write(
        &tmp,
        "core/credit/src/error.rs",
        r#"
#[derive(errlanes::Rejection)]
#[rejection(code = "ZERO_AMOUNT", description = "amount cannot be zero")]
pub struct ZeroAmount;
"#,
    );

    write(
        &tmp,
        "core/credit/src/entity.rs",
        r#"
#[derive(EsEvent)]
#[es_event(id = "ObligationId")]
pub enum ObligationEvent {
    Initialized { id: ObligationId, amount: Money, liquidation_date: Option<NaiveDate> },
    DueRecorded { due_date: NaiveDate },
    OverdueRecorded { ledger_tx_id: LedgerTxId, overdue_amount: Money },
    PaymentAllocated { payment_id: PaymentId, amount: Money },
    PaymentReversed { payment_id: PaymentId, amount: Money },
    Settled,
}

#[derive(EsEntity)]
pub struct Obligation {
    pub id: ObligationId,
    pub status: ObligationStatus,
    pub amount: Money,
    pub paid: Money,
    pub liquidation_date: Option<NaiveDate>,
    events: EntityEvents<ObligationEvent>,
}

#[derive(Builder)]
pub struct NewObligation {
    #[builder(start_fn)]
    id: ObligationId,
    amount: Money,
    liquidation_date: Option<NaiveDate>,
}

impl NewObligation {
    pub fn validate(&self) -> Result<(), ObligationError> {
        if self.amount.is_zero() {
            return Err(ZeroAmount);
        }
        Ok(())
    }
}

impl IntoEvents<ObligationEvent> for NewObligation {
    fn into_events(self) -> EntityEvents<ObligationEvent> {
        EntityEvents::init(
            self.id,
            [ObligationEvent::Initialized {
                id: self.id,
                amount: self.amount,
                liquidation_date: self.liquidation_date,
            }],
        )
    }
}

impl TryFromEvents<ObligationEvent> for Obligation {
    fn try_from_events(events: EntityEvents<ObligationEvent>) -> Result<Self, EsEntityError> {
        let mut builder = ObligationBuilder::default();
        let mut paid = Money::zero();
        for event in events.iter_all() {
            match event {
                ObligationEvent::Initialized { id, amount, liquidation_date } => {
                    builder = builder
                        .id(*id)
                        .amount(*amount)
                        .status(ObligationStatus::Scheduled)
                        .liquidation_date(*liquidation_date);
                }
                ObligationEvent::DueRecorded { .. } => {
                    builder = builder.status(ObligationStatus::Due);
                }
                ObligationEvent::OverdueRecorded { .. } => {
                    builder = builder.status(ObligationStatus::Overdue);
                }
                ObligationEvent::PaymentAllocated { amount, .. } => {
                    paid += *amount;
                }
                ObligationEvent::PaymentReversed { amount, .. } => {
                    paid -= *amount;
                }
                ObligationEvent::Settled => {
                    builder = builder.status(ObligationStatus::Settled);
                }
            }
        }
        builder.paid(paid).events(events).build()
    }
}

impl Obligation {
    // Plain getters — MUST be omitted!
    pub fn id(&self) -> ObligationId {
        self.id
    }

    pub fn liquidation_date(&self) -> Option<NaiveDate> {
        self.liquidation_date
    }

    // Queries with a rule — MUST be captured with their rule!
    pub fn outstanding(&self) -> Money {
        self.amount - self.paid
    }

    pub fn is_due_for_liquidation(&self, day: NaiveDate) -> bool {
        self.status == ObligationStatus::Overdue
            && self.liquidation_date.is_some_and(|d| day >= d)
    }

    // Private helper function holding refusal check (Bug Fix #2)
    fn ensure_due(&self) -> Result<(), ObligationError> {
        if self.status != ObligationStatus::Due {
            return Err(NotDue);
        }
        Ok(())
    }

    pub fn record_due(&mut self, due_date: NaiveDate) -> Result<Idempotent<()>, ObligationError> {
        idempotency_guard!(
            self.events.iter_all().rev(),
            already_applied: ObligationEvent::DueRecorded { .. }
        );
        if self.status != ObligationStatus::Scheduled {
            return Err(NotScheduled);
        }
        self.events.push(ObligationEvent::DueRecorded { due_date });
        self.status = ObligationStatus::Due;
        Ok(Idempotent::Executed(()))
    }

    pub fn record_overdue(&mut self, ledger_tx_id: LedgerTxId) -> Result<Idempotent<()>, ObligationError> {
        idempotency_guard!(
            self.events.iter_all().rev(),
            already_applied: ObligationEvent::OverdueRecorded { .. }
        );
        self.ensure_due()?;
        let overdue_amount = self.outstanding();
        self.events.push(ObligationEvent::OverdueRecorded {
            ledger_tx_id,
            overdue_amount,
        });
        self.status = ObligationStatus::Overdue;
        Ok(Idempotent::Executed(()))
    }

    pub fn allocate_payment(
        &mut self,
        payment_id: PaymentId,
        amount: Money,
    ) -> Result<Idempotent<()>, ObligationError> {
        // Bug Fix #3: comma inside struct pattern AND resets_on must be preserved!
        idempotency_guard!(
            self.events.iter_all().rev(),
            already_applied: ObligationEvent::PaymentAllocated { payment_id: id, .. } if *id == payment_id,
            resets_on: ObligationEvent::PaymentReversed { payment_id: id, .. } if *id == payment_id,
        );
        if self.outstanding().is_zero() {
            return Ok(Idempotent::AlreadyApplied);
        }
        if self.status == ObligationStatus::Settled {
            return Err(AlreadySettled);
        }
        self.events.push(ObligationEvent::PaymentAllocated { payment_id, amount });
        self.paid += amount;
        if self.paid >= self.amount {
            // Bug Fix #1: fieldless / unit event must be recorded!
            self.events.push(ObligationEvent::Settled);
            self.status = ObligationStatus::Settled;
        }
        Ok(Idempotent::Executed(()))
    }
}
"#,
    );

    // Bug Fix #4: complex #[es_repo(columns(...))] with create/update/list_for/find_by/scope
    write(
        &tmp,
        "core/credit/src/repo.rs",
        r#"
#[derive(EsRepo, Debug, Clone)]
#[es_repo(
    entity = "Obligation",
    err = "ObligationError",
    tbl_prefix = "core_credit",
    delete = "soft",
    in_op_only,
    post_persist_hook = "publish_events",
    columns(
        credit_facility_id(ty = "CreditFacilityId", create(accessor = "facility_id()"), update(accessor = "facility_id()", persist = false), list_for(by(id, created_at))),
        status(ty = "ObligationStatus", list_by),
        due_date(ty = "NaiveDate", create(accessor = "due_date()"), update(accessor = "due_date()")),
        external_id(ty = "Option<String>", find_by(in_op), scope(variant = "Tenant")),
        liquidation_date,
    )
)]
pub struct ObligationRepo {
    pool: PgPool,
}
"#,
    );

    // Item #10a: Public events leaving Obligation
    write(
        &tmp,
        "core/credit/src/publisher.rs",
        r#"
impl ObligationPublisher {
    pub async fn publish(&self, new_events: LastPersisted<'_, ObligationEvent>) {
        let events = new_events.filter_map(|e| match &e.event {
            ObligationEvent::OverdueRecorded { .. } => Some(CoreCreditEvent::ObligationOverdue(e)),
            ObligationEvent::Settled => Some(CoreCreditEvent::ObligationSettled(e)),
            _ => None,
        });
        self.outbox.publish_all_persisted(op, events).await;
    }
}
"#,
    );

    // Item #9: Job using Obligation
    write(
        &tmp,
        "core/credit/src/jobs/transition.rs",
        r#"
pub struct TransitionObligations {
    repo: ObligationRepo,
}

impl Effect for TransitionObligations {
    const NAME: &'static str = "job.credit.transition-obligations";
    type Capabilities = Caps<DbOnly>;
    type Args = ObligationId;
    type Done = ();
    type Error = CreditFault;

    async fn run<S: OpSource>(&self, run: Run<'_, Self, S>, id: ObligationId) {
        let mut obligation = self.repo.find_by_id(id).await?;
        obligation.record_overdue(LedgerTxId::new())?;
        Ok(())
    }
}
"#,
    );

    run_git(&tmp, &["add", "."]);
    run_git(&tmp, &["commit", "-m", "base entity"]);

    // Second commit: modify entity (add a guard, change query rule, add a DB column)
    write(
        &tmp,
        "core/credit/src/entity.rs",
        r#"
#[derive(EsEvent)]
#[es_event(id = "ObligationId")]
pub enum ObligationEvent {
    Initialized { id: ObligationId, amount: Money, liquidation_date: Option<NaiveDate> },
    DueRecorded { due_date: NaiveDate },
    OverdueRecorded { ledger_tx_id: LedgerTxId, overdue_amount: Money },
    PaymentAllocated { payment_id: PaymentId, amount: Money },
    PaymentReversed { payment_id: PaymentId, amount: Money },
    Settled,
    WrittenOff,
}

#[derive(EsEntity)]
pub struct Obligation {
    pub id: ObligationId,
    pub status: ObligationStatus,
    pub amount: Money,
    pub paid: Money,
    pub liquidation_date: Option<NaiveDate>,
    events: EntityEvents<ObligationEvent>,
}

#[derive(Builder)]
pub struct NewObligation {
    #[builder(start_fn)]
    id: ObligationId,
    amount: Money,
    liquidation_date: Option<NaiveDate>,
}

impl NewObligation {
    pub fn validate(&self) -> Result<(), ObligationError> {
        if self.amount.is_zero() {
            return Err(ZeroAmount);
        }
        Ok(())
    }
}

impl IntoEvents<ObligationEvent> for NewObligation {
    fn into_events(self) -> EntityEvents<ObligationEvent> {
        EntityEvents::init(
            self.id,
            [ObligationEvent::Initialized {
                id: self.id,
                amount: self.amount,
                liquidation_date: self.liquidation_date,
            }],
        )
    }
}

impl TryFromEvents<ObligationEvent> for Obligation {
    fn try_from_events(events: EntityEvents<ObligationEvent>) -> Result<Self, EsEntityError> {
        let mut builder = ObligationBuilder::default();
        let mut paid = Money::zero();
        for event in events.iter_all() {
            match event {
                ObligationEvent::Initialized { id, amount, liquidation_date } => {
                    builder = builder
                        .id(*id)
                        .amount(*amount)
                        .status(ObligationStatus::Scheduled)
                        .liquidation_date(*liquidation_date);
                }
                ObligationEvent::DueRecorded { .. } => {
                    builder = builder.status(ObligationStatus::Due);
                }
                ObligationEvent::OverdueRecorded { .. } => {
                    builder = builder.status(ObligationStatus::Overdue);
                }
                ObligationEvent::PaymentAllocated { amount, .. } => {
                    paid += *amount;
                }
                ObligationEvent::PaymentReversed { amount, .. } => {
                    paid -= *amount;
                }
                ObligationEvent::Settled => {
                    builder = builder.status(ObligationStatus::Settled);
                }
                ObligationEvent::WrittenOff => {
                    builder = builder.status(ObligationStatus::WrittenOff);
                }
            }
        }
        builder.paid(paid).events(events).build()
    }
}

impl Obligation {
    pub fn id(&self) -> ObligationId {
        self.id
    }

    pub fn liquidation_date(&self) -> Option<NaiveDate> {
        self.liquidation_date
    }

    pub fn outstanding(&self) -> Money {
        self.amount - self.paid
    }

    pub fn is_due_for_liquidation(&self, day: NaiveDate) -> bool {
        self.status == ObligationStatus::Overdue
            && self.liquidation_date.is_some_and(|d| day > d)
    }

    fn ensure_due(&self) -> Result<(), ObligationError> {
        if self.status != ObligationStatus::Due {
            return Err(NotDue);
        }
        Ok(())
    }

    pub fn record_due(&mut self, due_date: NaiveDate) -> Result<Idempotent<()>, ObligationError> {
        idempotency_guard!(
            self.events.iter_all().rev(),
            already_applied: ObligationEvent::DueRecorded { .. }
        );
        if self.status != ObligationStatus::Scheduled {
            return Err(NotScheduled);
        }
        self.events.push(ObligationEvent::DueRecorded { due_date });
        self.status = ObligationStatus::Due;
        Ok(Idempotent::Executed(()))
    }

    pub fn record_overdue(&mut self, ledger_tx_id: LedgerTxId) -> Result<Idempotent<()>, ObligationError> {
        idempotency_guard!(
            self.events.iter_all().rev(),
            already_applied: ObligationEvent::OverdueRecorded { .. }
        );
        self.ensure_due()?;
        let overdue_amount = self.outstanding();
        self.events.push(ObligationEvent::OverdueRecorded {
            ledger_tx_id,
            overdue_amount,
        });
        self.status = ObligationStatus::Overdue;
        Ok(Idempotent::Executed(()))
    }

    pub fn allocate_payment(
        &mut self,
        payment_id: PaymentId,
        amount: Money,
    ) -> Result<Idempotent<()>, ObligationError> {
        idempotency_guard!(
            self.events.iter_all().rev(),
            already_applied: ObligationEvent::PaymentAllocated { payment_id: id, .. } if *id == payment_id,
            resets_on: ObligationEvent::PaymentReversed { payment_id: id, .. } if *id == payment_id,
        );
        if self.outstanding().is_zero() {
            return Ok(Idempotent::AlreadyApplied);
        }
        if self.status == ObligationStatus::Settled {
            return Err(AlreadySettled);
        }
        if self.status == ObligationStatus::WrittenOff {
            return Err(AlreadyWrittenOff);
        }
        self.events.push(ObligationEvent::PaymentAllocated { payment_id, amount });
        self.paid += amount;
        if self.paid >= self.amount {
            self.events.push(ObligationEvent::Settled);
            self.status = ObligationStatus::Settled;
        }
        Ok(Idempotent::Executed(()))
    }
}
"#,
    );

    run_git(&tmp, &["add", "."]);
    run_git(&tmp, &["commit", "-m", "add WrittenOff and adjust liquidation rule"]);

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

    // Verify NO ledger or standalone rejections section!
    assert!(!atlas_txt.contains("ledger_template"), "{atlas_txt}");
    assert!(!atlas_txt.contains("ledger_purposes"), "{atlas_txt}");
    assert!(!atlas_txt.contains("rejections:"), "{atlas_txt}");
    assert!(
        atlas_txt.contains("effect pub TransitionObligations \"job.credit.transition-obligations\""),
        "{atlas_txt}"
    );

    // Item 1: Fields + optionality
    assert!(
        atlas_txt.contains("pub liquidation_date: Option<NaiveDate> [optional]"),
        "{atlas_txt}"
    );
    // Item 2: Events + fields
    assert!(
        atlas_txt.contains("OverdueRecorded { ledger_tx_id: LedgerTxId, overdue_amount: Money }"),
        "{atlas_txt}"
    );
    // Item 3: Creation (needs, checks, initial events + values)
    assert!(atlas_txt.contains("create NewObligation:"), "{atlas_txt}");
    assert!(
        atlas_txt.contains("reject ZeroAmount when self.amount.is_zero()"),
        "{atlas_txt}"
    );
    // Item 4 & Bug Fix #2: Refusal in helper function propagated!
    assert!(
        atlas_txt.contains("reject NotDue when self.status != ObligationStatus::Due (via ensure_due)"),
        "{atlas_txt}"
    );
    // Item 4 & Bug Fix #3: Comma inside pattern NOT truncated AND resets_on captured!
    assert!(
        atlas_txt.contains(
            "idempotent_if: ObligationEvent::PaymentAllocated { payment_id: id, .. } if *id == payment_id resets_on: ObligationEvent::PaymentReversed { payment_id: id, .. } if *id == payment_id"
        ),
        "{atlas_txt}"
    );
    // Item 4: Early no-op return captured!
    assert!(
        atlas_txt.contains("idempotent_if: when self.outstanding().is_zero()"),
        "{atlas_txt}"
    );
    // Item 4 & Bug Fix #1: Unit/fieldless event `Settled` recorded!
    assert!(
        atlas_txt.contains("emit Settled when self.paid >= self.amount"),
        "{atlas_txt}"
    );
    // Item 5: Values written into each event (local `overdue_amount` resolved to `self.outstanding()`!)
    assert!(
        atlas_txt.contains(
            "emit OverdueRecorded { ledger_tx_id, overdue_amount = self.outstanding() }"
        ),
        "{atlas_txt}"
    );
    // Item 6: Event order inferred!
    assert!(
        atlas_txt.contains("Initialized -> DueRecorded (via record_due)"),
        "{atlas_txt}"
    );
    assert!(
        atlas_txt.contains("DueRecorded -> OverdueRecorded (via record_overdue)"),
        "{atlas_txt}"
    );
    // Item 7: What each event changes (field AND value!)
    assert!(
        atlas_txt.contains("OverdueRecorded: status = ObligationStatus::Overdue"),
        "{atlas_txt}"
    );
    assert!(
        atlas_txt.contains("PaymentAllocated: paid += amount"),
        "{atlas_txt}"
    );
    // Item 8: Domain functions (`fn ... [likely query]`) with rule kept, plain getters omitted!
    assert!(
        atlas_txt.contains("fn pub is_due_for_liquidation(day: NaiveDate) -> bool [likely query] ="),
        "{atlas_txt}"
    );
    assert!(
        atlas_txt.contains("fn pub outstanding() -> Money [likely query] = self.amount - self.paid"),
        "{atlas_txt}"
    );
    assert!(!atlas_txt.contains("fn pub id("), "{atlas_txt}");
    assert!(
        !atlas_txt.contains("fn pub liquidation_date("),
        "{atlas_txt}"
    );
    // Item 9: Who uses it!
    assert!(
        atlas_txt.contains("[core-credit] effect TransitionObligations -> record_overdue()"),
        "{atlas_txt}"
    );
    // Item 10a: Public events leaving entity!
    assert!(
        atlas_txt.contains("OverdueRecorded => CoreCreditEvent::ObligationOverdue [persistent]"),
        "{atlas_txt}"
    );
    // Item 10b & Bug Fix #4: ALL 5 DB columns preserved (none dropped!)
    assert!(
        atlas_txt.contains("credit_facility_id: CreditFacilityId [list_for, immutable]"),
        "{atlas_txt}"
    );
    assert!(atlas_txt.contains("status: ObligationStatus [list_by]"), "{atlas_txt}");
    assert!(atlas_txt.contains("due_date: NaiveDate"), "{atlas_txt}");
    assert!(
        atlas_txt.contains("external_id: Option<String> [scope:Tenant, find_by]"),
        "{atlas_txt}"
    );
    assert!(atlas_txt.contains("liquidation_date: ?"), "{atlas_txt}");

    let sm_txt = std::fs::read_to_string(tmp.join("atlas.archetype.sourcemap")).unwrap();
    assert!(sm_txt.contains("entity:core-credit::Obligation"));
    assert!(sm_txt.contains("core/credit/src/entity.rs"));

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
    assert!(diff_txt.contains("+ event WrittenOff"), "{diff_txt}");
    assert!(
        diff_txt.contains("+ apply WrittenOff: status = ObligationStatus::WrittenOff"),
        "{diff_txt}"
    );
    assert!(
        diff_txt.contains("+ reject AlreadyWrittenOff when self.status == ObligationStatus::WrittenOff"),
        "{diff_txt}"
    );
    assert!(
        diff_txt.contains("fn Obligation::is_due_for_liquidation [likely query]"),
        "{diff_txt}"
    );

    let diff_sm_txt = std::fs::read_to_string(tmp.join("diff.archetype.sourcemap")).unwrap();
    assert!(diff_sm_txt.contains("cmd:core-credit::Obligation::allocate_payment"));

    // 3. Test self-contained HTML output (Atlas + Diff) and deterministic GitHub sourcemap export
    run_git(&tmp, &["remote", "add", "origin", "git@github.com:acme/lana-test.git"]);

    let atlas_html_out = tmp.join("atlas.html");
    let atlas_html_status = Command::new(bin)
        .arg(&tmp)
        .arg("--ref")
        .arg("HEAD")
        .arg("-o")
        .arg(&atlas_html_out)
        .status()
        .expect("run archetype atlas html");
    assert!(atlas_html_status.success());
    let atlas_html = std::fs::read_to_string(&atlas_html_out).unwrap();
    assert!(atlas_html.contains("<!doctype html>") || atlas_html.contains("<!DOCTYPE html>"));
    assert!(atlas_html.contains(r#""mode":"atlas""#));
    assert!(atlas_html.contains("WrittenOff"));
    assert!(atlas_html.contains(r#""github_url":"https://github.com/acme/lana-test""#));
    assert!(atlas_html.contains(r#""repo_root":null"#));
    assert!(atlas_html.contains(r#""atlas":{"#));
    assert!(atlas_html.contains(r#""sourcemap":{"#));
    assert!(atlas_html.contains(r#""entity:core-credit::Obligation""#));
    assert!(atlas_html.contains(r#""cmd:core-credit::Obligation::allocate_payment""#));
    assert!(atlas_html.contains(r#""query:core-credit::Obligation::is_due_for_liquidation""#));

    // Re-running on the same ref must be byte-for-byte deterministic
    let atlas_html_out2 = tmp.join("atlas2.html");
    let atlas_html_status2 = Command::new(bin)
        .arg(&tmp)
        .arg("--ref")
        .arg("HEAD")
        .arg("-o")
        .arg(&atlas_html_out2)
        .status()
        .expect("run archetype atlas html second time");
    assert!(atlas_html_status2.success());
    let atlas_html2 = std::fs::read_to_string(&atlas_html_out2).unwrap();
    assert_eq!(atlas_html, atlas_html2, "HTML atlas export must be byte-for-byte deterministic");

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
    assert!(diff_html.contains("AlreadyWrittenOff"));
    assert!(diff_html.contains(r#""github_url":"https://github.com/acme/lana-test""#));
    assert!(diff_html.contains(r#""base_sha":"#));
    assert!(diff_html.contains(r#""base_atlas":{"#));
    assert!(diff_html.contains(r#""diff":{"#));
    assert!(diff_html.contains(r#""base_sourcemap":{"#));

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn fsm_order_branch_rules_bon_builder_derived_state_and_ord_work() {
    let tmp = std::env::temp_dir().join(format!("archetype-e2e-fsm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    write(
        &tmp,
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"core/col\"]\n",
    );
    write(
        &tmp,
        "core/col/Cargo.toml",
        r#"[package]
name = "core-col"
version = "0.1.0"
edition = "2024"

[dependencies]
es-entity = "0.24"
"#,
    );

    write(
        &tmp,
        "core/col/src/entity.rs",
        r#"
fn receivable_in(status: ObStatus) -> Option<AccountId> {
    match status {
        ObStatus::NotYetDue => Some(acc1),
        ObStatus::Due => Some(acc2),
        ObStatus::Overdue => Some(acc3),
        ObStatus::Paid => None,
    }
}

#[derive(EsEvent)]
#[es_event(id = "ObId")]
pub enum ObEvent {
    Initialized { id: ObId, amount: Money },
    DueRecorded { due_amount: Money },
    OverdueRecorded { overdue_amount: Money },
    PaymentAllocated { payment_id: PaymentId, alloc_id: AllocId, outstanding: Money },
    Completed { alloc_id: AllocId },
}

#[derive(EsEntity)]
pub struct Ob {
    pub id: ObId,
    initial_amount: Money,
    dates: LifecycleDates,
    events: EntityEvents<ObEvent>,
}

pub struct LifecycleDates {
    due: Date,
    overdue: Option<Date>,
}

impl LifecycleDates {
    pub(crate) fn next_step(&self, status: ObStatus, as_of: Date) -> Option<Step> {
        match (status, self.overdue) {
            (ObStatus::NotYetDue, _) if self.due <= as_of => Some(Step::Due(self.due)),
            (ObStatus::Due, Some(overdue)) if overdue <= as_of => Some(Step::Overdue(overdue)),
            _ => None,
        }
    }
}

pub struct NewOb {
    id: ObId,
    amount: Money,
    birth: Vec<Step>,
}

#[bon::bon]
impl NewOb {
    #[builder(start_fn = builder, finish_fn = build)]
    pub fn try_new(id: ObId, amount: Money, as_of: Date) -> Result<Self, Err> {
        if amount.is_zero() {
            return Err(ZeroAmount);
        }
        Ok(Self { id, amount, birth: vec![] })
    }
}

impl IntoEvents<ObEvent> for NewOb {
    fn into_events(self) -> EntityEvents<ObEvent> {
        let mut evs = vec![ObEvent::Initialized { id: self.id, amount: self.amount }];
        if let Some(step) = self.birth.first() {
            if matches!(step, Step::Due(_)) {
                evs.push(ObEvent::DueRecorded { due_amount: self.amount });
                if self.birth.len() > 1 {
                    evs.push(ObEvent::OverdueRecorded { overdue_amount: self.amount });
                }
            }
        }
        EntityEvents::init(self.id, evs)
    }
}

impl TryFromEvents<ObEvent> for Ob {
    fn try_from_events(events: EntityEvents<ObEvent>) -> Result<Self, EsEntityError> {
        let mut builder = Ob::hydrator();
        for event in events.iter_all() {
            match event {
                ObEvent::Initialized { id, amount } => {
                    builder.id(*id).initial_amount(*amount);
                }
                _ => {}
            }
        }
        builder.build(events)
    }
}

impl Ord for Ob {
    fn cmp(&self, other: &Self) -> Ordering {
        self.dates.due.cmp(&other.dates.due)
    }
}

impl Ob {
    pub fn status(&self) -> ObStatus {
        self.events
            .iter_all()
            .rev()
            .find_map(|e| match e {
                ObEvent::DueRecorded { .. } => Some(ObStatus::Due),
                ObEvent::OverdueRecorded { .. } => Some(ObStatus::Overdue),
                ObEvent::Completed { .. } => Some(ObStatus::Paid),
                ObEvent::Initialized { .. } | ObEvent::PaymentAllocated { .. } => None,
            })
            .unwrap_or(ObStatus::NotYetDue)
    }

    pub fn outstanding(&self) -> Money {
        self.events
            .iter_all()
            .rev()
            .find_map(|e| match e {
                ObEvent::PaymentAllocated { outstanding, .. } => Some(*outstanding),
                _ => None,
            })
            .unwrap_or(self.initial_amount)
    }

    pub fn receivable_account_id(&self) -> Option<AccountId> {
        receivable_in(self.status())
    }

    pub(crate) fn transition(&mut self, as_of: Date) -> Idempotent<()> {
        let Some(step) = self.dates.next_step(self.status(), as_of) else {
            return Idempotent::AlreadyApplied;
        };
        match step {
            Step::Due(_) => self.record_due(),
            Step::Overdue(_) => self.record_overdue(),
        }
        Idempotent::Executed(())
    }

    fn record_due(&mut self) {
        let outstanding = self.outstanding();
        self.events.push(ObEvent::DueRecorded { due_amount: outstanding });
    }

    fn record_overdue(&mut self) {
        let outstanding = self.outstanding();
        self.events.push(ObEvent::OverdueRecorded { overdue_amount: outstanding });
    }

    pub(crate) fn allocate_payment(
        &mut self,
        payment_id: PaymentId,
        available: Money,
    ) -> Result<Idempotent<()>, Err> {
        idempotency_guard!(
            self.events.iter_all().rev(),
            already_applied: ObEvent::PaymentAllocated { payment_id: id, .. } if id == payment_id
        );
        let _acc = self.receivable_account_id().ok_or(PaidAlready)?;
        let alloc_id = AllocId::new();
        let outstanding = self.outstanding() - available;
        self.events.push(ObEvent::PaymentAllocated {
            payment_id,
            alloc_id,
            outstanding,
        });
        if outstanding.is_zero() {
            self.events.push(ObEvent::Completed { alloc_id });
        }
        Ok(Idempotent::Executed(()))
    }
}
"#,
    );

    let bin = env!("CARGO_BIN_EXE_archetype");
    let out = tmp.join("atlas.archetype");
    let status = Command::new(bin)
        .arg(&tmp)
        .arg("-o")
        .arg(&out)
        .status()
        .expect("run archetype");
    assert!(status.success());

    let txt = std::fs::read_to_string(&out).unwrap();

    // 1. Exact atomic FSM event order: resting state -> emitted event/batch per command call!
    assert!(txt.contains("Initialized -> DueRecorded (via create, transition)"), "{txt}");
    assert!(txt.contains("Initialized -> [DueRecorded, OverdueRecorded] (via create)"), "{txt}");
    assert!(txt.contains("Initialized -> PaymentAllocated (via allocate_payment)"), "{txt}");
    assert!(txt.contains("Initialized -> [PaymentAllocated, Completed] (via allocate_payment)"), "{txt}");
    assert!(txt.contains("DueRecorded -> OverdueRecorded (via transition)"), "{txt}");
    assert!(txt.contains("DueRecorded -> PaymentAllocated (via allocate_payment)"), "{txt}");
    assert!(txt.contains("DueRecorded -> [PaymentAllocated, Completed] (via allocate_payment)"), "{txt}");
    assert!(txt.contains("OverdueRecorded -> PaymentAllocated (via allocate_payment)"), "{txt}");
    assert!(txt.contains("OverdueRecorded -> [PaymentAllocated, Completed] (via allocate_payment)"), "{txt}");
    assert!(txt.contains("PaymentAllocated -> PaymentAllocated (via allocate_payment)"), "{txt}");
    assert!(txt.contains("PaymentAllocated -> [PaymentAllocated, Completed] (via allocate_payment)"), "{txt}");
    assert!(txt.contains("PaymentAllocated -> DueRecorded (via transition)"), "{txt}");
    assert!(txt.contains("PaymentAllocated -> OverdueRecorded (via transition)"), "{txt}");
    assert!(!txt.contains("OverdueRecorded -> DueRecorded"), "{txt}");
    assert!(!txt.contains("Initialized -> OverdueRecorded ("), "{txt}");
    assert!(!txt.contains("Initialized -> Completed"), "{txt}");
    assert!(!txt.contains("DueRecorded -> Completed"), "{txt}");
    assert!(!txt.contains("OverdueRecorded -> Completed"), "{txt}");
    assert!(!txt.contains("PaymentAllocated -> Completed"), "{txt}");
    assert!(!txt.contains("Completed -> "), "{txt}");

    // 2. Due & overdue rules expanded onto BOTH `create` and `transition`, and private helpers folded!
    assert!(
        txt.contains("emit DueRecorded { due_amount = self.outstanding() } when status == ObStatus::NotYetDue && self.dates.due <= as_of"),
        "{txt}"
    );
    assert!(
        txt.contains("emit OverdueRecorded { overdue_amount = self.outstanding() } when status == ObStatus::Due && self.dates.overdue matches Some(overdue) && overdue <= as_of"),
        "{txt}"
    );
    assert!(!txt.contains("fn priv record_due"), "{txt}");
    assert!(!txt.contains("fn priv record_overdue"), "{txt}");

    // 3. `bon::bon` constructor inputs (`as_of`, NOT internal `birth`)
    assert!(txt.contains("needs: id: ObId, amount: Money, as_of: Date"), "{txt}");
    assert!(!txt.contains("birth:"), "{txt}");

    // 4. Event-derived state shown in `apply:` for all events
    assert!(txt.contains("DueRecorded: status = ObStatus::Due"), "{txt}");
    assert!(txt.contains("OverdueRecorded: status = ObStatus::Overdue"), "{txt}");
    assert!(txt.contains("PaymentAllocated: outstanding = outstanding"), "{txt}");
    assert!(txt.contains("Completed: status = ObStatus::Paid"), "{txt}");

    // 5. Shared fresh ID (`alloc_id`) NOT duplicated as `AllocId::new()`
    assert!(txt.contains("emit Completed { alloc_id } when outstanding.is_zero()"), "{txt}");
    assert!(!txt.contains("alloc_id = AllocId::new()"), "{txt}");

    // 6. `impl Ord` captured
    assert!(txt.contains("ord: self.dates.due.cmp(&other.dates.due)"), "{txt}");

    // 7. First-class Value Object (`LifecycleDates`) extracted once at crate level
    assert!(txt.contains("value pub LifecycleDates"), "{txt}");
    assert!(
        txt.contains("fn pub(crate) next_step(status: ObStatus, as_of: Date) -> Option<Step> [likely query] ="),
        "{txt}"
    );
    assert!(txt.contains("used_by: core-col::Ob"), "{txt}");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn custom_repo_sql_fns_and_migrations_diff_cleanly() {
    let tmp = std::env::temp_dir().join(format!("archetype-e2e-repo-mig-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    run_git(&tmp, &["init", "-b", "main"]);
    run_git(&tmp, &["config", "user.email", "test@example.com"]);
    run_git(&tmp, &["config", "user.name", "Test"]);

    write(
        &tmp,
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"core/prop\", \"lana/app\"]\n",
    );
    write(
        &tmp,
        "core/prop/Cargo.toml",
        "[package]\nname = \"core-prop\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nes-entity = \"0.24\"\n",
    );
    write(
        &tmp,
        "lana/app/Cargo.toml",
        "[package]\nname = \"lana-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(&tmp, "lana/app/src/lib.rs", "");
    write(&tmp, "core/prop/src/lib.rs", "pub mod entity;\n");
    write(
        &tmp,
        "core/prop/src/entity.rs",
        r##"
#[derive(EsEvent)]
#[es_event(id = "PropId")]
pub enum PropEvent {
    Initialized { id: PropId },
}

#[derive(EsEntity)]
pub struct Prop {
    pub id: PropId,
    pub status: PropStatus,
    events: EntityEvents<PropEvent>,
}

pub enum PropStatus {
    Open,
    Accepted,
    Declined,
}

#[derive(EsRepo)]
#[es_repo(entity = "Prop", tbl_prefix = "core", columns(status(ty = "PropStatus")))]
pub struct PropRepo;

impl PropRepo {
    pub async fn has_open(&self, product_id: ProductId) -> Result<bool, PropFault> {
        let ok = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM core_props WHERE product_id = $1 AND status = 'Open')"#,
            product_id as ProductId,
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(ok)
    }
}
"##,
    );
    write(
        &tmp,
        "lana/app/migrations/0001_init.sql",
        r#"
CREATE TABLE core_props (
    id UUID PRIMARY KEY,
    product_id UUID NOT NULL,
    status VARCHAR NOT NULL
);

CREATE INDEX idx_core_props_open
    ON core_props (product_id)
    WHERE status = 'Open';
"#,
    );

    run_git(&tmp, &["add", "."]);
    run_git(&tmp, &["commit", "-m", "base"]);

    // Modify repo SQL predicate + enum + migration index & column
    write(
        &tmp,
        "core/prop/src/entity.rs",
        r##"
#[derive(EsEvent)]
#[es_event(id = "PropId")]
pub enum PropEvent {
    Initialized { id: PropId },
}

#[derive(EsEntity)]
pub struct Prop {
    pub id: PropId,
    pub status: PropStatus,
    events: EntityEvents<PropEvent>,
}

pub enum PropStatus {
    Open,
    Accepted,
    Activated,
    Declined,
}

#[derive(EsRepo)]
#[es_repo(entity = "Prop", tbl_prefix = "core", columns(status(ty = "PropStatus")))]
pub struct PropRepo;

impl PropRepo {
    pub async fn has_open(&self, product_id: ProductId) -> Result<bool, PropFault> {
        let ok = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM core_props WHERE product_id = $1 AND status NOT IN ($2, $3))"#,
            product_id as ProductId,
            PropStatus::Activated as PropStatus,
            PropStatus::Declined as PropStatus,
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(ok)
    }
}
"##,
    );
    write(
        &tmp,
        "lana/app/migrations/0001_init.sql",
        r#"
CREATE TABLE core_props (
    id UUID PRIMARY KEY,
    product_id UUID NOT NULL,
    status VARCHAR NOT NULL,
    activated_at TIMESTAMPTZ
);

CREATE INDEX idx_core_props_open
    ON core_props (product_id) INCLUDE (id)
    WHERE status NOT IN ('Activated', 'Declined');
"#,
    );

    run_git(&tmp, &["add", "."]);
    run_git(&tmp, &["commit", "-m", "update repo sql and migration"]);

    let bin = env!("CARGO_BIN_EXE_archetype");
    let diff_out = tmp.join("diff.archetype");
    let status = Command::new(bin)
        .args(["diff", "HEAD~1..HEAD"])
        .arg(&tmp)
        .arg("-o")
        .arg(&diff_out)
        .status()
        .expect("run archetype diff");
    assert!(status.success());

    let diff_txt = std::fs::read_to_string(&diff_out).unwrap();
    assert!(
        diff_txt.contains("repo fn Prop::has_open"),
        "{diff_txt}"
    );
    assert!(
        diff_txt.contains("status NOT IN ($2, $3)")
            && diff_txt.contains("$2=PropStatus::Activated")
            && diff_txt.contains("$3=PropStatus::Declined"),
        "{diff_txt}"
    );
    assert!(
        diff_txt.contains("value PropStatus") && diff_txt.contains("+ variant Activated"),
        "{diff_txt}"
    );
    assert!(
        diff_txt.contains("migrations:")
            && diff_txt.contains("table core_props")
            && diff_txt.contains("+ col activated_at: TIMESTAMPTZ")
            && diff_txt.contains(
                "+ index idx_core_props_open (product_id) INCLUDE (id) WHERE status NOT IN ('Activated', 'Declined')"
            ),
        "{diff_txt}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn domain_services_extract_link_diff_and_render_html() {
    let tmp = std::env::temp_dir().join(format!("archetype-e2e-svc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    run_git(&tmp, &["init", "-b", "main"]);
    run_git(&tmp, &["config", "user.email", "test@example.com"]);
    run_git(&tmp, &["config", "user.name", "Test"]);

    write(
        &tmp,
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"core/credit\"]\n",
    );
    write(
        &tmp,
        "core/credit/Cargo.toml",
        "[package]\nname = \"core-credit\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(
        &tmp,
        "core/credit/src/proposal.rs",
        r#"
#[derive(EsEvent)]
#[es_event(id = "ProposalId")]
pub enum ProposalEvent {
    Initialized { id: ProposalId },
    Accepted,
}

#[derive(EsEntity)]
pub struct Proposal {
    pub id: ProposalId,
    events: EntityEvents<ProposalEvent>,
}

impl Proposal {
    pub fn accept(&mut self) -> Result<Idempotent<()>, AcceptRejection> {
        self.events.push(ProposalEvent::Accepted);
        Ok(Idempotent::Executed(()))
    }
}

#[derive(EsRepo)]
#[es_repo(entity = "Proposal", tbl_prefix = "core")]
pub struct ProposalRepo;
"#,
    );
    write(
        &tmp,
        "core/credit/src/proposal/service.rs",
        r#"
pub(crate) struct ProposalService {
    repo: ProposalRepo,
}

impl ProposalService {
    pub(crate) fn new(repo: ProposalRepo) -> Self {
        Self { repo }
    }

    pub(crate) async fn accept<I: IamTypes>(
        &self,
        ctx: &mut impl AuthedWriteCtx<I>,
        id: ProposalId,
    ) -> Result<
        Idempotent<()>,
        CreditFail<AcceptRejection>,
    >
    where
        ScopeOf<I>: Into<ProposalScope>,
    {
        let mut p = self.repo.find_by_id_in_op(ctx.op(), id).await?;
        let res = p.accept()?;
        self.repo.update_in_op(ctx.op(), &mut p).await?;
        Ok(res)
    }

    pub(crate) async fn find_by_id<I: IamTypes>(
        &self,
        ctx: &mut impl AuthedQueryCtx<I>,
        id: ProposalId,
    ) -> Result<
        Proposal,
        CreditFault,
    >
    where
        ScopeOf<I>: Into<ProposalScope>,
    {
        self.repo.find_by_id_in_op(ctx.executor(), id).await
    }
}
"#,
    );
    write(
        &tmp,
        "core/credit/src/service.rs",
        r#"
pub struct CreditService {
    proposals: ProposalService,
    ledger: Arc<CreditLedger>,
}

impl CreditService {
    pub fn proposals(&self) -> &ProposalService {
        &self.proposals
    }

    pub async fn accept_proposal<I: IamTypes>(
        &self,
        ctx: &mut impl AuthedWriteCtx<I>,
        id: ProposalId,
    ) -> Result<(), CreditFail<AcceptRejection>>
    where
        ScopeOf<I>: Into<ProposalScope> + Into<CustomerScope>,
    {
        let _p = self.proposals.find_by_id(ctx, id).await?;
        self.proposals.accept(ctx, id).await?;
        Ok(())
    }
}
"#,
    );
    write(
        &tmp,
        "core/credit/src/effects.rs",
        r#"
pub struct AcceptProposalEffect {
    service: CreditService,
}

impl Effect for AcceptProposalEffect {
    const NAME: &'static str = "command.credit.accept-proposal";
    async fn run(&self, id: ProposalId) {
        let _ = self.service.accept_proposal(&mut ctx, id).await;
    }
}
"#,
    );

    run_git(&tmp, &["add", "."]);
    run_git(&tmp, &["commit", "-m", "base services"]);

    // Modify CreditService::accept_proposal to also post to ledger
    write(
        &tmp,
        "core/credit/src/service.rs",
        r#"
pub struct CreditService {
    proposals: ProposalService,
    ledger: Arc<CreditLedger>,
}

impl CreditService {
    pub fn proposals(&self) -> &ProposalService {
        &self.proposals
    }

    pub async fn accept_proposal<I: IamTypes>(
        &self,
        ctx: &mut impl AuthedWriteCtx<I>,
        id: ProposalId,
    ) -> Result<(), CreditFail<AcceptRejection>>
    where
        ScopeOf<I>: Into<ProposalScope> + Into<CustomerScope>,
    {
        let _p = self.proposals.find_by_id(ctx, id).await?;
        self.proposals.accept(ctx, id).await?;
        self.ledger.post_activation(ctx, id).await?;
        Ok(())
    }
}
"#,
    );
    run_git(&tmp, &["add", "."]);
    run_git(&tmp, &["commit", "-m", "post activation to ledger"]);

    let bin = env!("CARGO_BIN_EXE_archetype");
    let atlas_out = tmp.join("atlas.archetype");
    let status = Command::new(bin)
        .arg(&tmp)
        .arg("-o")
        .arg(&atlas_out)
        .status()
        .expect("run archetype atlas");
    assert!(status.success());

    let atlas_txt = std::fs::read_to_string(&atlas_out).unwrap();
    assert!(
        atlas_txt.contains("service pub(crate) ProposalService [aggregate]"),
        "{atlas_txt}"
    );
    assert!(
        atlas_txt.contains("service pub CreditService [orchestrator]"),
        "{atlas_txt}"
    );
    assert!(
        atlas_txt.contains("reject: AcceptRejection")
            && !atlas_txt.contains("reject: CreditFault"),
        "{atlas_txt}"
    );
    assert!(
        atlas_txt.contains("-> [service] ProposalService::find_by_id")
            && atlas_txt.contains("-> [service] ProposalService::accept")
            && atlas_txt.contains("-> [ledger] CreditLedger::post_activation"),
        "{atlas_txt}"
    );
    assert!(
        atlas_txt.contains("called_by: [effect] core-credit::AcceptProposalEffect"),
        "{atlas_txt}"
    );
    assert!(
        atlas_txt.contains("[core-credit] service ProposalService::accept -> accept()"),
        "{atlas_txt}"
    );

    let diff_html = tmp.join("diff.html");
    let status = Command::new(bin)
        .args(["diff", "HEAD~1..HEAD", "--html"])
        .arg(&tmp)
        .arg("-o")
        .arg(&diff_html)
        .status()
        .expect("run archetype diff html");
    assert!(status.success());

    let html = std::fs::read_to_string(&diff_html).unwrap();
    assert!(
        html.contains("svc_op:core-credit::CreditService::accept_proposal"),
        "expected svc_op sourcemap/source key in diff html"
    );
    assert!(
        html.contains("post_activation"),
        "expected ledger step in diff html"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn effects_hosts_authz_stages_spawns_and_diff_work() {
    let tmp = std::env::temp_dir().join(format!("archetype-e2e-eff-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    run_git(&tmp, &["init", "-b", "main"]);
    run_git(&tmp, &["config", "user.email", "test@example.com"]);
    run_git(&tmp, &["config", "user.name", "Test"]);

    write(
        &tmp,
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"core/pay\"]\n",
    );
    write(
        &tmp,
        "core/pay/Cargo.toml",
        "[package]\nname = \"core-pay\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(
        &tmp,
        "core/pay/src/service.rs",
        r#"
pub struct PayoutService {
    submit_job: JobEffect<SubmitPayoutArgs>,
}

impl PayoutService {
    pub async fn submit<I: IamTypes>(
        &self,
        ctx: &mut impl AuthedWriteCtx<I>,
        id: PayoutId,
    ) -> Result<(), PayFault> {
        self.submit_job.spawn_in_op(ctx.op(), SubmitPayoutArgs { payout_id: id }).await?;
        Ok(())
    }

    pub async fn maybe_find(&self, ctx: impl AuthedQueryCtx<InternalIam>, id: PayoutId) -> Result<Option<Payout>, PayFault> {
        Ok(None)
    }

    pub async fn record_submitted(&self, ctx: &mut impl AuthedWriteCtx<InternalIam>, id: PayoutId) -> Result<(), PayFault> {
        Ok(())
    }
}
"#,
    );
    write(
        &tmp,
        "core/pay/src/effects.rs",
        r#"
pub const SUBMIT_PAYOUT_CMD: &str = "command.pay.submit";
pub const SUBMIT_PAYOUT_JOB: &str = "job.pay.submit-provider";
const PROVIDER_ACTOR: Actor = Actor::new("PAY_PROVIDER_SYNC");

pub struct SubmitPayoutCmd {
    use_case: UseCase<Iam>,
    service: PayoutService,
}

impl Effect for SubmitPayoutCmd
where
    ScopeOf<Iam>: Into<PayoutScope>,
{
    const NAME: &'static str = SUBMIT_PAYOUT_CMD;
    type Capabilities = Caps<DbOnly>;
    type Args = SubmitPayoutCmdArgs;
    type Done = ();
    type Error = UseCaseFail<SubmitRejection>;

    async fn run<S: OpSource>(&self, run: Run<'_, Self, S>, args: SubmitPayoutCmdArgs) -> Result<EffectOutcome<Self, S>, Self::Error> {
        let mut tx = run.begin_transactional(async move |op| {
            Ok(self.use_case.mint_write_with(op, args.sub, PayObject::payout(args.id), PayAction::PAYOUT_SUBMIT).await?)
        }).await?;
        self.service.submit(tx.ctx(), args.id).await?;
        Ok(tx.done(()))
    }
}

pub struct SubmitPayoutArgs {
    pub payout_id: PayoutId,
}

impl JobEffectArgs for SubmitPayoutArgs {
    fn key(&self) -> Option<EffectKey> {
        Some(EffectKey::from(self.payout_id.to_string()))
    }
}

pub struct SubmitPayoutJob {
    use_case: InternalUseCase,
    service: PayoutService,
}

impl Effect for SubmitPayoutJob {
    const NAME: &'static str = SUBMIT_PAYOUT_JOB;
    type Capabilities = Caps<WithIo>;
    type Args = SubmitPayoutArgs;
    type Done = ();
    type Error = PayFault;

    async fn run<S: OpSource>(&self, run: Run<'_, Self, S>, args: SubmitPayoutArgs) -> Result<EffectOutcome<Self, S>, PayFault> {
        let io = run.begin_io(async || Ok(self.use_case.mint_io_for_system(PROVIDER_ACTOR))).await?;
        let _ = self.service.maybe_find(io.ctx(), args.payout_id).await?;
        let mut tx = io.into_transactional().await?;
        self.service.record_submitted(tx.ctx(), args.payout_id).await?;
        Ok(tx.done(()))
    }
}

pub struct CorePay {
    submit_payout: SynchronousEffect<SubmitPayoutCmd>,
}

impl CorePay {
    pub fn init(use_case: &UseCase<Iam>, jobs: &mut Jobs, service: &PayoutService) -> Self {
        let submit_payout = SynchronousHost::new(use_case).register(SubmitPayoutCmd::new(use_case, service));
        let mut job_host = JobHost::new(jobs);
        let _submit_job = job_host.register(
            SubmitPayoutJob::new(&use_case.internal(), service),
            JobConfig { max_concurrent: Some(4), ..Default::default() },
        );
        Self { submit_payout }
    }

    pub async fn submit(&self, args: SubmitPayoutCmdArgs) {
        let _ = self.submit_payout.execute(args).await;
    }
}
"#,
    );

    run_git(&tmp, &["add", "."]);
    run_git(&tmp, &["commit", "-m", "base effects"]);

    // Change authz action on SubmitPayoutCmd
    write(
        &tmp,
        "core/pay/src/effects.rs",
        r#"
pub const SUBMIT_PAYOUT_CMD: &str = "command.pay.submit";
pub const SUBMIT_PAYOUT_JOB: &str = "job.pay.submit-provider";
const PROVIDER_ACTOR: Actor = Actor::new("PAY_PROVIDER_SYNC");

pub struct SubmitPayoutCmd {
    use_case: UseCase<Iam>,
    service: PayoutService,
}

impl Effect for SubmitPayoutCmd
where
    ScopeOf<Iam>: Into<PayoutScope>,
{
    const NAME: &'static str = SUBMIT_PAYOUT_CMD;
    type Capabilities = Caps<DbOnly>;
    type Args = SubmitPayoutCmdArgs;
    type Done = ();
    type Error = UseCaseFail<SubmitRejection>;

    async fn run<S: OpSource>(&self, run: Run<'_, Self, S>, args: SubmitPayoutCmdArgs) -> Result<EffectOutcome<Self, S>, Self::Error> {
        let mut tx = run.begin_transactional(async move |op| {
            Ok(self.use_case.mint_write_with(op, args.sub, PayObject::payout(args.id), PayAction::PAYOUT_EXECUTE).await?)
        }).await?;
        self.service.submit(tx.ctx(), args.id).await?;
        Ok(tx.done(()))
    }
}

pub struct SubmitPayoutArgs {
    pub payout_id: PayoutId,
}

impl JobEffectArgs for SubmitPayoutArgs {
    fn key(&self) -> Option<EffectKey> {
        Some(EffectKey::from(self.payout_id.to_string()))
    }
}

pub struct SubmitPayoutJob {
    use_case: InternalUseCase,
    service: PayoutService,
}

impl Effect for SubmitPayoutJob {
    const NAME: &'static str = SUBMIT_PAYOUT_JOB;
    type Capabilities = Caps<WithIo>;
    type Args = SubmitPayoutArgs;
    type Done = ();
    type Error = PayFault;

    async fn run<S: OpSource>(&self, run: Run<'_, Self, S>, args: SubmitPayoutArgs) -> Result<EffectOutcome<Self, S>, PayFault> {
        let io = run.begin_io(async || Ok(self.use_case.mint_io_for_system(PROVIDER_ACTOR))).await?;
        let _ = self.service.maybe_find(io.ctx(), args.payout_id).await?;
        let mut tx = io.into_transactional().await?;
        self.service.record_submitted(tx.ctx(), args.payout_id).await?;
        Ok(tx.done(()))
    }
}

pub struct CorePay {
    submit_payout: SynchronousEffect<SubmitPayoutCmd>,
}

impl CorePay {
    pub fn init(use_case: &UseCase<Iam>, jobs: &mut Jobs, service: &PayoutService) -> Self {
        let submit_payout = SynchronousHost::new(use_case).register(SubmitPayoutCmd::new(use_case, service));
        let mut job_host = JobHost::new(jobs);
        let _submit_job = job_host.register(
            SubmitPayoutJob::new(&use_case.internal(), service),
            JobConfig { max_concurrent: Some(4), ..Default::default() },
        );
        Self { submit_payout }
    }

    pub async fn submit(&self, args: SubmitPayoutCmdArgs) {
        let _ = self.submit_payout.execute(args).await;
    }
}
"#,
    );
    run_git(&tmp, &["add", "."]);
    run_git(&tmp, &["commit", "-m", "change authz action"]);

    let bin = env!("CARGO_BIN_EXE_archetype");
    let atlas_out = tmp.join("atlas.archetype");
    let status = Command::new(bin)
        .arg(&tmp)
        .arg("-o")
        .arg(&atlas_out)
        .status()
        .expect("run archetype atlas");
    assert!(status.success());

    let atlas_txt = std::fs::read_to_string(&atlas_out).unwrap();
    assert!(
        atlas_txt.contains("effect pub SubmitPayoutCmd \"command.pay.submit\" [sync, db_only]"),
        "{atlas_txt}"
    );
    assert!(
        atlas_txt.contains("authz: mint_write(PayObject::payout, PayAction::PAYOUT_EXECUTE)"),
        "{atlas_txt}"
    );
    assert!(
        atlas_txt.contains("called_by: [fn] core-pay::CorePay::submit"),
        "{atlas_txt}"
    );
    assert!(
        atlas_txt.contains("effect pub SubmitPayoutJob \"job.pay.submit-provider\" [job, with_io]"),
        "{atlas_txt}"
    );
    assert!(
        atlas_txt.contains("host: key=payout_id, max_concurrent=4"),
        "{atlas_txt}"
    );
    assert!(
        atlas_txt.contains("stage [io] authz: system_io(PAY_PROVIDER_SYNC)")
            && atlas_txt.contains("-> [service] PayoutService::maybe_find")
            && atlas_txt.contains("stage [tx]")
            && atlas_txt.contains("-> [service] PayoutService::record_submitted"),
        "{atlas_txt}"
    );
    assert!(
        atlas_txt.contains("-> [spawn] SubmitPayoutJob::spawn_in_op")
            && atlas_txt.contains("called_by: [service] core-pay::PayoutService::submit"),
        "{atlas_txt}"
    );

    let diff_out = tmp.join("diff.archetype");
    let status = Command::new(bin)
        .args(["diff", "HEAD~1..HEAD"])
        .arg(&tmp)
        .arg("-o")
        .arg(&diff_out)
        .status()
        .expect("run archetype diff");
    assert!(status.success());
    let diff_txt = std::fs::read_to_string(&diff_out).unwrap();
    assert!(
        diff_txt.contains("effect SubmitPayoutCmd changed [sync]")
            && diff_txt.contains("- authz mint_write(PayObject::payout, PayAction::PAYOUT_SUBMIT)")
            && diff_txt.contains("+ authz mint_write(PayObject::payout, PayAction::PAYOUT_EXECUTE)"),
        "{diff_txt}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn triggers_plans_and_extra_effect_handles_work() {
    let tmp = std::env::temp_dir().join(format!("archetype-e2e-step3-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    run_git(&tmp, &["init", "-b", "main"]);
    run_git(&tmp, &["config", "user.email", "test@example.com"]);
    run_git(&tmp, &["config", "user.name", "Test"]);

    write(
        &tmp,
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"core/pay\", \"core/eod\"]\n",
    );
    write(
        &tmp,
        "core/pay/Cargo.toml",
        "[package]\nname = \"core-pay\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(
        &tmp,
        "core/eod/Cargo.toml",
        "[package]\nname = \"core-eod\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ncore-pay = { path = \"../pay\" }\n",
    );

    write(
        &tmp,
        "core/pay/src/lib.rs",
        r#"
pub const RECON_PHASE: &str = "pay-recon";

pub struct WebhookPayload;
pub struct ProcessProviderWebhook;
impl Effect for ProcessProviderWebhook {
    const NAME: &'static str = "command.pay.process-webhook";
    type Capabilities = Caps<WithIo>;
    type Args = WebhookPayload;
    type Done = ();
    type Error = PayFault;
    async fn run<S: OpSource>(&self, run: Run<'_, Self, S>, _args: WebhookPayload) -> Result<EffectOutcome<Self, S>, PayFault> {
        let tx = run.begin_transactional(async move |_op| Ok(self.use_case.mint_write_for_system(ACTOR))).await?;
        Ok(tx.done(()))
    }
}

pub struct HandleWebhook {
    webhooks: InboxEffect<WebhookPayload>,
}
impl Effect for HandleWebhook {
    const NAME: &'static str = "command.pay.handle-webhook";
    type Capabilities = Caps<WithIo>;
    type Args = HandleWebhookArgs;
    type Done = ();
    type Error = PayFault;
    async fn run<S: OpSource>(&self, run: Run<'_, Self, S>, _args: HandleWebhookArgs) -> Result<EffectOutcome<Self, S>, PayFault> {
        let _ = self.webhooks.persist_and_queue(WebhookPayload).await?;
        Ok(run.done(()))
    }
}

pub struct ReconcileItemArgs;
pub struct ReconcileItem;
impl Effect for ReconcileItem {
    const NAME: &'static str = "worker.pay.reconcile-item";
    type Capabilities = Caps<DbOnly>;
    type Args = Vec<ReconcileItemArgs>;
    type Done = ();
    type Error = PayFault;
    async fn run<S: OpSource>(&self, run: Run<'_, Self, S>, _args: Vec<ReconcileItemArgs>) -> Result<EffectOutcome<Self, S>, PayFault> {
        Ok(run.done(()))
    }
}

pub struct RunRecon {
    batch: BatchEffect<ReconcileItemArgs>,
}
impl Effect for RunRecon {
    const NAME: &'static str = "process.pay.recon";
    type Capabilities = Caps<DbOnly>;
    type Args = EodContext;
    type Done = PhaseOutcome;
    type Error = PayFault;
    async fn run<S: OpSource>(&self, run: Run<'_, Self, S>, _args: EodContext) -> Result<EffectOutcome<Self, S>, PayFault> {
        let tx = run.begin_transactional(async move |_op| Ok(())).await?;
        let _ = self.batch.spawn_all_in_op(tx.op(), vec![]).await?;
        Ok(tx.done(PhaseOutcome))
    }
}

pub struct RecordPaymentArgs;
pub struct RecordPayment;
impl Effect for RecordPayment {
    const NAME: &'static str = "command.pay.record-payment";
    type Capabilities = Caps<DbOnly>;
    type Args = RecordPaymentArgs;
    type Done = ();
    type Error = PayFault;
    async fn run<S: OpSource>(&self, run: Run<'_, Self, S>, _args: RecordPaymentArgs) -> Result<EffectOutcome<Self, S>, PayFault> {
        Ok(run.done(()))
    }
}

pub struct RecordPaymentTrigger;
impl<E> OutboxTrigger<E> for RecordPaymentTrigger {
    type Args = RecordPaymentArgs;
    const SUBSCRIBER: &'static str = "outbox.record-payment";
    fn from_event(&self, event: &PersistentOutboxEvent<E>) -> Option<RecordPaymentArgs> {
        let e = event.as_event::<CorePayEvent>()?;
        match e {
            CorePayEvent::ReceiptCleared { .. } => Some(RecordPaymentArgs),
            CorePayEvent::PayoutSubmitted { .. } | CorePayEvent::PayoutFailed { .. } => None,
        }
    }
}

pub struct CorePay {
    recon: JobEffect<EodContext>,
}
impl CorePay {
    pub fn init(jobs: &mut Jobs) -> Self {
        let _inbox = InboxHost::new(pool, jobs).register(ProcessProviderWebhook, InboxConfig);
        let _batch = IsolatedBatchHost::new(jobs).register(ReconcileItem, BatchConfig);
        let recon = JobHost::new(jobs).register(RunRecon, JobConfig);
        let record_payment = JobHost::new(jobs).register(RecordPayment, JobConfig);
        OutboxTriggers::new(outbox).register(RecordPaymentTrigger, &record_payment);
        Self { recon }
    }
    pub fn recon_phase(&self) -> EodPhase {
        EodPhase::blocking(RECON_PHASE, self.recon.clone())
    }
}
"#,
    );

    write(
        &tmp,
        "core/eod/src/lib.rs",
        r#"
pub struct EodProcessManager;
impl Effect for EodProcessManager {
    const NAME: &'static str = "process.eod.manager";
    type Capabilities = Caps<WithIo, MayPause>;
    type Args = EodArgs;
    type Done = ();
    type Error = EodFault;
    async fn run<S: OpSource>(&self, run: Run<'_, Self, S>, _args: EodArgs) -> Result<EffectOutcome<Self, S>, EodFault> {
        Ok(run.done(()))
    }
}

pub fn build_eod_plan(recon: EodPhase) -> EodPhases {
    EodPhases::try_new([recon]).unwrap()
}

pub fn wire(core_pay: &CorePay) {
    let _plan = build_eod_plan(core_pay.recon_phase());
}
"#,
    );

    run_git(&tmp, &["add", "."]);
    run_git(&tmp, &["commit", "-m", "base step3"]);

    // Add a second trigger event variant
    write(
        &tmp,
        "core/pay/src/lib.rs",
        &std::fs::read_to_string(tmp.join("core/pay/src/lib.rs"))
            .unwrap()
            .replace(
                "CorePayEvent::ReceiptCleared { .. } => Some(RecordPaymentArgs),",
                "CorePayEvent::ReceiptCleared { .. } | CorePayEvent::ReceiptSettled { .. } => Some(RecordPaymentArgs),",
            ),
    );
    run_git(&tmp, &["add", "."]);
    run_git(&tmp, &["commit", "-m", "add ReceiptSettled trigger"]);

    let bin = env!("CARGO_BIN_EXE_archetype");
    let atlas_out = tmp.join("atlas.archetype");
    let status = Command::new(bin)
        .arg(&tmp)
        .arg("-o")
        .arg(&atlas_out)
        .status()
        .expect("run archetype atlas");
    assert!(status.success());

    let atlas_txt = std::fs::read_to_string(&atlas_out).unwrap();
    assert!(
        atlas_txt.contains("-> [spawn] ProcessProviderWebhook::persist_and_queue"),
        "{atlas_txt}"
    );
    assert!(
        atlas_txt.contains("-> [spawn] ReconcileItem::spawn_all_in_op"),
        "{atlas_txt}"
    );
    assert!(
        atlas_txt.contains(
            "on: CorePayEvent::ReceiptCleared, CorePayEvent::ReceiptSettled (via RecordPaymentTrigger \"outbox.record-payment\")"
        ),
        "{atlas_txt}"
    );
    assert!(
        !atlas_txt.contains("PayoutSubmitted"),
        "expected `=> None` arms to be excluded from trigger events: {atlas_txt}"
    );
    assert!(
        atlas_txt.contains("plan EodPlan (orchestrator: core-eod::EodProcessManager)")
            && atlas_txt.contains("phase pay-recon [blocking] -> core-pay::RunRecon"),
        "{atlas_txt}"
    );

    let diff_out = tmp.join("diff.archetype");
    let status = Command::new(bin)
        .args(["diff", "HEAD~1..HEAD"])
        .arg(&tmp)
        .arg("-o")
        .arg(&diff_out)
        .status()
        .expect("run archetype diff");
    assert!(status.success());
    let diff_txt = std::fs::read_to_string(&diff_out).unwrap();
    assert!(
        diff_txt.contains("effect RecordPayment changed [job]")
            && diff_txt.contains("+ trigger CorePayEvent::ReceiptCleared, CorePayEvent::ReceiptSettled (via RecordPaymentTrigger)")
            && diff_txt.contains("- trigger CorePayEvent::ReceiptCleared (via RecordPaymentTrigger)"),
        "{diff_txt}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn ingress_graphql_http_and_io_permit_external_leaves_work() {
    let tmp = std::env::temp_dir().join(format!("archetype-e2e-step4-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    run_git(&tmp, &["init", "-b", "main"]);
    run_git(&tmp, &["config", "user.email", "test@example.com"]);
    run_git(&tmp, &["config", "user.name", "Test"]);

    write(
        &tmp,
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"lib/ext-mail\", \"core/pay\", \"lana/app\", \"lana/admin-server\"]\n",
    );
    write(
        &tmp,
        "lib/ext-mail/Cargo.toml",
        "[package]\nname = \"ext-mail\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(
        &tmp,
        "core/pay/Cargo.toml",
        "[package]\nname = \"core-pay\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\next-mail = { path = \"../../lib/ext-mail\" }\n",
    );
    write(
        &tmp,
        "lana/app/Cargo.toml",
        "[package]\nname = \"lana-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ncore-pay = { path = \"../../core/pay\" }\n",
    );
    write(
        &tmp,
        "lana/admin-server/Cargo.toml",
        "[package]\nname = \"admin-server\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nlana-app = { path = \"../app\" }\n",
    );

    write(
        &tmp,
        "lib/ext-mail/src/lib.rs",
        r#"
pub struct MailClient;
impl MailClient {
    pub async fn send_receipt(&self, permit: IoPermit<'_>, to: &str) -> Result<(), MailError> {
        Ok(())
    }
}
"#,
    );

    write(
        &tmp,
        "core/pay/src/lib.rs",
        r#"
use ext_mail::MailClient;

pub struct PayService {
    mail: MailClient,
}
impl PayService {
    pub async fn list_payouts<I: IamTypes>(&self, ctx: impl AuthedQueryCtx<I>) -> Result<Vec<Payout>, PayFault> {
        Ok(vec![])
    }
}

pub struct CreatePayout {
    use_case: UseCase<Iam>,
    mail: MailClient,
}
impl Effect for CreatePayout {
    const NAME: &'static str = "command.pay.create-payout";
    type Capabilities = Caps<WithIo>;
    type Args = CreatePayoutArgs;
    type Done = ();
    type Error = UseCaseFail<CreatePayoutRejection>;
    async fn run<S: OpSource>(&self, run: Run<'_, Self, S>, args: CreatePayoutArgs) -> Result<EffectOutcome<Self, S>, Self::Error> {
        let io = run.begin_io(async || Ok(self.use_case.mint_io_for_system(ACTOR))).await?;
        self.mail.send_receipt(io.permit(), &args.email).await?;
        Ok(io.done(()))
    }
}

pub struct CorePay {
    service: PayService,
    create_payout: SynchronousEffect<CreatePayout>,
}
impl CorePay {
    pub async fn create_payout(&self, args: CreatePayoutArgs) {
        let _ = self.create_payout.execute(args).await;
    }
    pub async fn list_payouts(&self) {
        let _ = self.service.list_payouts(ctx).await;
    }
}
"#,
    );

    write(
        &tmp,
        "lana/app/src/lib.rs",
        r#"
pub mod pay {
    pub type Pay = core_pay::CorePay;
}

pub struct HandleWebhook;
impl Effect for HandleWebhook {
    const NAME: &'static str = "command.lana.handle-webhook";
    type Capabilities = Caps<WithIo>;
    type Args = WebhookArgs;
    type Done = ();
    type Error = AppFault;
    async fn run<S: OpSource>(&self, run: Run<'_, Self, S>, _args: WebhookArgs) -> Result<EffectOutcome<Self, S>, AppFault> {
        Ok(run.done(()))
    }
}

pub struct LanaApp(Arc<LanaAppInner>);
impl Deref for LanaApp {
    type Target = LanaAppInner;
    fn deref(&self) -> &Self::Target { &self.0 }
}

pub struct LanaAppInner {
    pay: pay::Pay,
    handle_webhook: SynchronousEffect<HandleWebhook>,
}
impl LanaAppInner {
    pub fn pay(&self) -> &pay::Pay { &self.pay }
    pub async fn handle_webhook(&self, args: WebhookArgs) {
        let _ = self.handle_webhook.execute(args).await;
    }
}
"#,
    );

    write(
        &tmp,
        "lana/admin-server/src/schema.rs",
        r#"
pub struct Query;
#[Object]
impl Query {
    async fn payouts(&self, ctx: &Context<'_>) -> Result<Vec<PayoutGql>, GqlFailure> {
        let (app, _sub) = app_and_sub_from_ctx!(ctx);
        app.pay().list_payouts().await;
        Ok(vec![])
    }
}

pub struct Mutation;
#[Object]
impl Mutation {
    async fn payout_create(
        &self,
        ctx: &Context<'_>,
        input: PayoutCreateInput,
    ) -> Result<PayoutCreatePayload, GqlFault> {
        let (app, _sub) = app_and_sub_from_ctx!(ctx);
        exec_mutation_rejected!(
            PayoutCreatePayload,
            Payout,
            ctx,
            app.pay().create_payout(input)
        )
    }
}

pub struct Subscription;
#[Subscription]
impl Subscription {
    async fn payout_updated(
        &self,
        ctx: &Context<'_>,
        id: PayoutId,
    ) -> Result<impl Stream<Item = Option<OrFault<PayoutGql>>>, GqlFailure> {
        let (app, _sub) = app_and_sub_from_ctx!(ctx);
        app.pay().list_payouts().await;
        let _m = |ev: &CorePayEvent| matches!(ev, CorePayEvent::PayoutSettled(_));
        todo!()
    }
}

async fn webhook(Extension(app): Extension<LanaApp>) -> impl IntoResponse {
    app.handle_webhook(WebhookArgs).await;
    StatusCode::OK
}

pub fn routes() -> Router<()> {
    Router::new().route("/webhook/rail/{provider}", post(webhook))
}
"#,
    );

    run_git(&tmp, &["add", "."]);
    run_git(&tmp, &["commit", "-m", "base step4"]);

    // Add a second query to test entrypoint diffing
    write(
        &tmp,
        "lana/admin-server/src/schema.rs",
        &std::fs::read_to_string(tmp.join("lana/admin-server/src/schema.rs"))
            .unwrap()
            .replace(
                "    async fn payouts(",
                "    async fn payout_count(&self, ctx: &Context<'_>) -> Result<i64, GqlFailure> { Ok(0) }\n    async fn payouts(",
            ),
    );
    run_git(&tmp, &["add", "."]);
    run_git(&tmp, &["commit", "-m", "add payout_count query"]);

    let bin = env!("CARGO_BIN_EXE_archetype");
    let atlas_out = tmp.join("atlas.archetype");
    let status = Command::new(bin)
        .arg(&tmp)
        .arg("-o")
        .arg(&atlas_out)
        .status()
        .expect("run archetype atlas");
    assert!(status.success());

    let atlas_txt = std::fs::read_to_string(&atlas_out).unwrap();
    assert!(
        atlas_txt.contains("-> [io] ext-mail::MailClient::send_receipt"),
        "expected IoPermit external io leaf: {atlas_txt}"
    );
    assert!(
        atlas_txt.contains("entrypoint gql_mutation payout_create(input: PayoutCreateInput) -> PayoutCreatePayload")
            && atlas_txt.contains("-> [effect] core-pay::CreatePayout::execute"),
        "expected GraphQL mutation linked through LanaApp/CorePay facade: {atlas_txt}"
    );
    assert!(
        atlas_txt.contains("entrypoint gql_query payouts() -> Vec<PayoutGql>")
            && atlas_txt.contains("-> [service] core-pay::PayService::list_payouts"),
        "expected GraphQL query linked to PayService: {atlas_txt}"
    );
    assert!(
        atlas_txt.contains("entrypoint gql_subscription payout_updated(id: PayoutId) -> Stream<PayoutGql>")
            && atlas_txt.contains("on: CorePayEvent::PayoutSettled"),
        "expected GraphQL subscription events: {atlas_txt}"
    );
    assert!(
        atlas_txt.contains("entrypoint http_route POST /webhook/rail/{provider}() -> Response")
            && atlas_txt.contains("-> [effect] lana-app::HandleWebhook::execute"),
        "expected HTTP webhook route linked to HandleWebhook: {atlas_txt}"
    );
    assert!(
        atlas_txt.contains("[gql_mutation] admin-server::payout_create"),
        "expected gql_mutation in CreatePayout called_by: {atlas_txt}"
    );
    assert!(
        atlas_txt.contains("[http_route] admin-server::POST /webhook/rail/{provider}"),
        "expected http_route in HandleWebhook called_by: {atlas_txt}"
    );

    let diff_out = tmp.join("diff.archetype");
    let status = Command::new(bin)
        .args(["diff", "HEAD~1..HEAD"])
        .arg(&tmp)
        .arg("-o")
        .arg(&diff_out)
        .status()
        .expect("run archetype diff");
    assert!(status.success());
    let diff_txt = std::fs::read_to_string(&diff_out).unwrap();
    assert!(
        diff_txt.contains("entrypoints:")
            && diff_txt.contains("gql_query payout_count added -> i64"),
        "{diff_txt}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn ledger_templates_postings_velocity_limits_and_diff_work() {
    let tmp = std::env::temp_dir().join(format!("archetype-e2e-step5-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    run_git(&tmp, &["init", "-b", "main"]);
    run_git(&tmp, &["config", "user.email", "test@example.com"]);
    run_git(&tmp, &["config", "user.name", "Test"]);

    write(
        &tmp,
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"core/credit\"]\n",
    );
    write(
        &tmp,
        "core/credit/Cargo.toml",
        "[package]\nname = \"core-credit\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(
        &tmp,
        "core/credit/src/lib.rs",
        "pub mod ledger;\npub mod service;\n",
    );
    write(
        &tmp,
        "core/credit/src/ledger.rs",
        r#"
pub struct AccrualAccounts<R> {
    pub receivable: AccountId<R>,
    pub income: AccountId<InterestIncome>,
}

pub struct PaymentGlAccounts {
    pub source: AccountId<CashSource>,
    pub holding: AccountId<PaymentHolding>,
}

pub struct PaymentMemoAccounts {
    pub memo_source: AccountId<MemoSource>,
    pub memo_holding: AccountId<MemoHolding>,
}

pub const ACCRUE_INTEREST: TemplateFamily<AccrualAccounts<ReceivableNotYetDue>> = TemplateFamily {
    code: "ACCRUE_INTEREST",
    entity_type: "InterestAccrualCycle",
    legs: &[
        &Leg {
            account: |a| a.receivable,
            direction: DebitOrCredit::Debit,
            layer: Layer::Settled,
        },
        &Leg {
            account: |a| a.income,
            direction: DebitOrCredit::Credit,
            layer: Layer::Settled,
        },
    ],
};

pub const RECORD_PAYMENT: Pair<PaymentGlAccounts, PaymentMemoAccounts> = Pair {
    on: TemplateFamily {
        code: "RECORD_PAYMENT",
        entity_type: "Payment",
        legs: &[
            &Leg { account: |a| a.source, direction: DebitOrCredit::Debit, layer: Layer::Settled },
            &Leg { account: |a| a.holding, direction: DebitOrCredit::Credit, layer: Layer::Settled },
        ],
    },
    off: TemplateFamily {
        code: "RECORD_PAYMENT_MEMO",
        entity_type: "Payment",
        legs: &[
            &Leg { account: |a| a.memo_source, direction: DebitOrCredit::Debit, layer: Layer::Pending },
            &Leg { account: |a| a.memo_holding, direction: DebitOrCredit::Credit, layer: Layer::Pending },
        ],
    },
};

pub const PAYOUT_SETTLED_CODE: &str = "PAYOUT_SETTLED";

pub struct PayoutSettled;
impl PayoutSettled {
    pub async fn ensure() -> Result<(), CreditFault> {
        let tx_input = NewTxTemplateTransaction::builder()
            .journal_id("params.journal_id")
            .effective("params.effective")
            .build()?;
        let entries = vec![
            NewTxTemplateEntry::builder()
                .entry_type("'PAYOUT_SETTLED_DR'")
                .currency("params.currency")
                .account_id("params.outbound")
                .direction("DEBIT")
                .layer("SETTLED")
                .units("params.amount")
                .build()?,
            NewTxTemplateEntry::builder()
                .entry_type("'PAYOUT_SETTLED_CR'")
                .currency("params.currency")
                .account_id("params.offset")
                .direction("CREDIT")
                .layer("SETTLED")
                .units("params.amount")
                .build()?,
        ];
        let _tpl = NewTxTemplate::builder()
            .code(PAYOUT_SETTLED_CODE)
            .transaction(tx_input)
            .entries(entries)
            .build();
        Ok(())
    }
}

pub struct OverdraftPrevention;
impl OverdraftPrevention {
    pub fn limit() -> Result<NewVelocityLimit, Fatal> {
        NewVelocityLimit::builder()
            .name("Overdraft Prevention")
            .limit(
                NewLimit::builder()
                    .balance(vec![
                        NewBalanceLimit::builder()
                            .layer("SETTLED")
                            .amount("decimal('0.0')")
                            .enforcement_direction("DEBIT")
                            .always_active()
                            .build()?,
                    ])
                    .build()?,
            )
            .build()
    }
}

pub struct CreditLedger;
impl CreditLedger {
    pub async fn bootstrap(&self) -> Result<(), CreditFault> {
        let _ = &ACCRUE_INTEREST;
        let _ = &RECORD_PAYMENT;
        Ok(())
    }

    fn build_accrual_posting(&self) {
        let _ = &ACCRUE_INTEREST;
    }

    pub async fn post_interest(&self) -> Result<(), CreditFault> {
        self.build_accrual_posting();
        Ok(())
    }

    pub async fn post_payment(&self) -> Result<(), CreditFault> {
        let _ = &RECORD_PAYMENT;
        Ok(())
    }

    pub async fn post_payout_settled(&self) -> Result<(), CreditFault> {
        let _ = PAYOUT_SETTLED_CODE;
        Ok(())
    }
}
"#,
    );
    write(
        &tmp,
        "core/credit/src/service.rs",
        r#"
pub struct CreditService {
    ledger: CreditLedger,
}

impl CreditService {
    pub async fn accrue<I: IamTypes>(
        &self,
        ctx: &mut impl AuthedWriteCtx<I>,
    ) -> Result<(), CreditFault> {
        self.ledger.post_interest().await?;
        Ok(())
    }
}
"#,
    );

    run_git(&tmp, &["add", "."]);
    run_git(&tmp, &["commit", "-m", "base step5"]);

    // Modify a posting layer and velocity limit amount for diff testing
    let updated = std::fs::read_to_string(tmp.join("core/credit/src/ledger.rs"))
        .unwrap()
        .replace(
            "direction: DebitOrCredit::Debit,\n            layer: Layer::Settled,",
            "direction: DebitOrCredit::Debit,\n            layer: Layer::Pending,",
        )
        .replace(".amount(\"decimal('0.0')\")", ".amount(\"decimal('100.0')\")");
    write(&tmp, "core/credit/src/ledger.rs", &updated);
    run_git(&tmp, &["add", "."]);
    run_git(&tmp, &["commit", "-m", "change accrual layer and overdraft limit"]);

    let bin = env!("CARGO_BIN_EXE_archetype");
    let atlas_out = tmp.join("atlas.archetype");
    let status = Command::new(bin)
        .arg(&tmp)
        .arg("-o")
        .arg(&atlas_out)
        .status()
        .expect("run archetype atlas");
    assert!(status.success());

    let atlas_txt = std::fs::read_to_string(&atlas_out).unwrap();
    assert!(
        atlas_txt.contains("tx_template ACCRUE_INTEREST [on, entity:InterestAccrualCycle]")
            && atlas_txt.contains("DR [PENDING] receivable (ReceivableNotYetDue)")
            && atlas_txt.contains("CR [SETTLED] income (InterestIncome)"),
        "expected enriched TemplateFamily postings: {atlas_txt}"
    );
    assert!(
        atlas_txt.contains("tx_template RECORD_PAYMENT [on, entity:Payment]")
            && atlas_txt.contains("tx_template RECORD_PAYMENT_MEMO [off, entity:Payment]")
            && atlas_txt.contains("DR [PENDING] memo_source (MemoSource)"),
        "expected Pair on/off templates: {atlas_txt}"
    );
    assert!(
        atlas_txt.contains("tx_template PAYOUT_SETTLED")
            && atlas_txt.contains("DR [SETTLED] params.outbound (params.amount) [params.currency] #PAYOUT_SETTLED_DR"),
        "expected NewTxTemplate::builder() entries inside vec![]: {atlas_txt}"
    );
    assert!(
        atlas_txt.contains("velocity_limit \"Overdraft Prevention\": DEBIT [SETTLED] <= decimal('100.0') [always_active]"),
        "expected NewVelocityLimit::builder(): {atlas_txt}"
    );
    assert!(
        atlas_txt.contains("[ledger] core-credit::CreditLedger::post_interest")
            && atlas_txt.contains("[service] core-credit::CreditService::accrue")
            && !atlas_txt.contains("CreditLedger::bootstrap"),
        "expected posted_by linked via self-helper without bootstrap noise: {atlas_txt}"
    );

    let diff_out = tmp.join("diff.archetype");
    let status = Command::new(bin)
        .args(["diff", "HEAD~1..HEAD"])
        .arg(&tmp)
        .arg("-o")
        .arg(&diff_out)
        .status()
        .expect("run archetype diff");
    assert!(status.success());
    let diff_txt = std::fs::read_to_string(&diff_out).unwrap();
    assert!(
        diff_txt.contains("ledger:")
            && diff_txt.contains("tx_template ACCRUE_INTEREST")
            && diff_txt.contains("velocity_limit \"Overdraft Prevention\""),
        "expected ledger diff entries: {diff_txt}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn domain_atlas_and_review_spec_bundle_work() {
    let tmp = std::env::temp_dir().join(format!("archetype-e2e-review-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    write(
        &tmp,
        "Cargo.toml",
        r#"[workspace]
members = ["core/credit", "lana/admin-server"]
"#,
    );
    write(
        &tmp,
        "core/credit/Cargo.toml",
        r#"[package]
name = "core-credit"
version = "0.1.0"
edition = "2024"
[dependencies]
es-entity = "0.24"
"#,
    );
    write(
        &tmp,
        "core/credit/src/lib.rs",
        r#"
#[derive(EsEvent)]
pub enum ProductEvent {
    Initialized {
        id: ProductId,
        name: String,
    },
    Activated,
}

#[derive(EsEntity)]
pub struct Product {
    pub id: ProductId,
    pub name: String,
    pub active: bool,
    events: EntityEvents<ProductEvent>,
}

impl TryFromEvents<ProductEvent> for Product {
    fn try_from_events(events: EntityEvents<ProductEvent>) -> Result<Self, EsEntityError> {
        let mut id = None;
        let mut name = None;
        let mut active = false;
        for ev in events.iter_all() {
            match ev {
                ProductEvent::Initialized { id: i, name: n } => {
                    id = Some(*i);
                    name = Some(n.clone());
                }
                ProductEvent::Activated => {
                    active = true;
                }
            }
        }
        Ok(Self { id: id.unwrap(), name: name.unwrap(), active, events })
    }
}

impl Product {
    pub fn activate(&mut self) -> Result<Idempotent<()>, ProductError> {
        idempotency_guard!(self.events.iter_all(), already_applied: ProductEvent::Activated);
        self.events.push(ProductEvent::Activated);
        Ok(Idempotent::Executed(()))
    }
}
"#,
    );
    write(
        &tmp,
        "lana/admin-server/Cargo.toml",
        r#"[package]
name = "admin-server"
version = "0.1.0"
edition = "2024"
[dependencies]
core-credit = { path = "../../core/credit" }
async-graphql = "7"
"#,
    );
    write(
        &tmp,
        "lana/admin-server/src/lib.rs",
        r#"
rejection_scalar!(
    #[doc = " A risk weight percentage."]
    pub RiskWeightPct(core_credit::RiskWeightPct): Decimal, display
);

#[derive(InputObject)]
pub struct CreateProductInput {
    pub name: String,
}
"#,
    );

    run_git(&tmp, &["init"]);
    run_git(&tmp, &["config", "user.email", "test@example.com"]);
    run_git(&tmp, &["config", "user.name", "Test"]);
    run_git(&tmp, &["add", "."]);
    run_git(&tmp, &["commit", "-m", "base review"]);

    write(
        &tmp,
        "core/credit/src/lib.rs",
        r#"
#[derive(EsEvent)]
pub enum ProductEvent {
    Initialized {
        id: ProductId,
        name: String,
        risk_weight: RiskWeightPct,
    },
    Activated,
}

#[derive(EsEntity)]
pub struct Product {
    pub id: ProductId,
    pub name: String,
    pub risk_weight: RiskWeightPct,
    pub active: bool,
    events: EntityEvents<ProductEvent>,
}

impl TryFromEvents<ProductEvent> for Product {
    fn try_from_events(events: EntityEvents<ProductEvent>) -> Result<Self, EsEntityError> {
        let mut id = None;
        let mut name = None;
        let mut risk_weight = None;
        let mut active = false;
        for ev in events.iter_all() {
            match ev {
                ProductEvent::Initialized { id: i, name: n, risk_weight: rw } => {
                    id = Some(*i);
                    name = Some(n.clone());
                    risk_weight = Some(*rw);
                }
                ProductEvent::Activated => {
                    active = true;
                }
            }
        }
        Ok(Self { id: id.unwrap(), name: name.unwrap(), risk_weight: risk_weight.unwrap(), active, events })
    }
}

impl Product {
    pub fn activate(&mut self) -> Result<Idempotent<()>, ProductError> {
        idempotency_guard!(self.events.iter_all(), already_applied: ProductEvent::Activated);
        self.events.push(ProductEvent::Activated);
        Ok(Idempotent::Executed(()))
    }
}
"#,
    );
    write(
        &tmp,
        "lana/admin-server/src/lib.rs",
        r#"
rejection_scalar!(
    #[doc = " A risk weight percentage."]
    pub RiskWeightPct(core_credit::RiskWeightPct): Decimal, display
);

#[derive(InputObject)]
pub struct CreateProductInput {
    pub name: String,
    pub risk_weight: RiskWeightPct,
}
"#,
    );
    run_git(&tmp, &["add", "."]);
    run_git(&tmp, &["commit", "-m", "add required risk_weight"]);

    let bin = env!("CARGO_BIN_EXE_archetype");

    // 1. Test `--domain <dir>`
    let dom_dir = tmp.join(".domain");
    let status = Command::new(bin)
        .arg("--domain")
        .arg(&dom_dir)
        .arg(&tmp)
        .status()
        .expect("run archetype --domain");
    assert!(status.success());
    assert!(dom_dir.join("entities/core-credit/Product.spec").exists());
    assert!(dom_dir.join("graphql/admin-server/_schema.spec").exists());
    assert!(dom_dir.join("crates.spec").exists());
    assert!(dom_dir.join("index.json").exists());
    assert!(dom_dir.join("sourcemap.json").exists());

    let schema_spec =
        std::fs::read_to_string(dom_dir.join("graphql/admin-server/_schema.spec")).unwrap();
    assert!(
        schema_spec.contains("scalar RiskWeightPct ="),
        "expected scalar name RiskWeightPct (not 'A' from doc comment): {schema_spec}"
    );

    // 2. Test `diff --review-dir <dir>`
    let rev_dir = tmp.join("review-out");
    let status = Command::new(bin)
        .args(["diff", "HEAD~1..HEAD", "--review-dir"])
        .arg(&rev_dir)
        .arg(&tmp)
        .status()
        .expect("run archetype diff --review-dir");
    assert!(status.success());

    let rev_spec = std::fs::read_to_string(rev_dir.join("review.spec")).unwrap();
    assert!(rev_spec.contains("## 1. SUMMARY"), "{rev_spec}");
    assert!(rev_spec.contains("migrations_changed: 0"), "{rev_spec}");
    assert!(rev_spec.contains("## 2. UNIFIED SPEC DIFFS"), "{rev_spec}");
    assert!(rev_spec.contains("## 3. TOUCHED RESOLVED STACKS"), "{rev_spec}");
    assert!(rev_spec.contains("## 4. OMISSION RADAR"), "{rev_spec}");
    assert!(
        rev_spec.contains("[HIGH] BREAKING_EVENT_SCHEMA_NO_MIGRATION"),
        "expected event schema breaking alert: {rev_spec}"
    );
    assert!(
        rev_spec.contains("[HIGH] BREAKING_GRAPHQL_REQUIRED_INPUT"),
        "expected GraphQL required input alert: {rev_spec}"
    );

    let rev_json_str = std::fs::read_to_string(rev_dir.join("review.json")).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&rev_json_str).unwrap();
    assert_eq!(parsed["summary"]["high_alerts"].as_u64(), Some(2));
    assert!(rev_dir.join("sourcemap.json").exists());

    // 3. Test `diff --review-json`
    let json_out = tmp.join("bundle.json");
    let status = Command::new(bin)
        .args(["diff", "HEAD~1..HEAD", "--review-json", "-o"])
        .arg(&json_out)
        .arg(&tmp)
        .status()
        .expect("run archetype diff --review-json");
    assert!(status.success());
    let json_val: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&json_out).unwrap()).unwrap();
    assert_eq!(json_val["summary"]["spec_files_modified"].as_u64(), Some(2));

    let _ = std::fs::remove_dir_all(&tmp);
}

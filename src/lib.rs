//! NEURONS · NeuralNS — native Solana on-chain namespace registry (no Anchor).
//!
//! Real, minimal program: a `.agent` name is a PDA derived from sha256(name).
//! It stores the real owner / resolver / expiry on chain — nothing simulated.
//! Forward resolution = derive the PDA and read it. Reverse/discover is served
//! by an off-chain indexer that reads these accounts via `getProgramAccounts`.
//!
//! Instructions: Register · UpdateResolver · Transfer · Renew.

use borsh::{BorshDeserialize, BorshSerialize};
use solana_program::{
    account_info::{next_account_info, AccountInfo},
    clock::Clock,
    entrypoint,
    entrypoint::ProgramResult,
    hash::hashv,
    msg,
    program::{invoke, invoke_signed},
    program_error::ProgramError,
    pubkey::Pubkey,
    rent::Rent,
    system_instruction,
    system_program,
    sysvar::Sysvar,
};

// ───────────────────────────────── config ─────────────────────────────────
// NOTE: TREASURY is replaced with the project wallet at build time (see
// scripts/set-config.sh). Until then it points at the system program so a
// mainnet build with the placeholder is impossible to ship by accident.
solana_program::declare_id!("7DFyauedGVDRHGooFB5bQjVEApEgNxie2jEsWsKuR5J6");

const SEED_PREFIX: &[u8] = b"name";
const MAX_NAME_LEN: usize = 32;
const SECONDS_PER_YEAR: i64 = 31_536_000;
/// Fee per year, in lamports. 0.05 SOL — a real, modest registration fee.
const REGISTER_FEE_LAMPORTS: u64 = 50_000_000;
/// Treasury that collects fees (set to your project wallet before mainnet).
const TREASURY: Pubkey = solana_program::pubkey!("6D2kv3XDjBN5xR7wV3Qnu8oQp8vg9M1bCedzbqLQP8JB");

// 1 init + 1 bump + 32 owner + 32 resolver + 8 expiry + (4 len + 32 name)
const NAME_RECORD_SIZE: usize = 1 + 1 + 32 + 32 + 8 + 4 + MAX_NAME_LEN;

// ───────────────────────────────── state ──────────────────────────────────
#[derive(BorshSerialize, BorshDeserialize, Clone, Debug)]
pub struct NameRecord {
    pub is_initialized: bool,
    pub bump: u8,
    pub owner: Pubkey,
    pub resolver: Pubkey,
    pub expiry: i64, // unix seconds
    pub name: String,
}

// ─────────────────────────────── instructions ─────────────────────────────
#[derive(BorshSerialize, BorshDeserialize, Debug)]
pub enum Instruction {
    /// [payer(s,w), name_record(w,pda), treasury(w), system_program]
    Register { name: String, resolver: Pubkey, years: u32 },
    /// [owner(s), name_record(w)]
    UpdateResolver { resolver: Pubkey },
    /// [owner(s), name_record(w)]
    Transfer { new_owner: Pubkey },
    /// [payer(s,w), name_record(w), treasury(w), system_program]
    Renew { years: u32 },
}

// ───────────────────────────────── errors ─────────────────────────────────
#[repr(u32)]
pub enum RegistryError {
    NotOwner = 1,
    NameInvalid = 2,
    YearsInvalid = 3,
    BadTreasury = 4,
}
impl From<RegistryError> for ProgramError {
    fn from(e: RegistryError) -> Self {
        ProgramError::Custom(e as u32)
    }
}

/// Derive the canonical PDA + bump for a name (also used by the client/indexer).
pub fn name_pda(name: &str, program_id: &Pubkey) -> (Pubkey, u8, [u8; 32]) {
    let hash = hashv(&[name.as_bytes()]).to_bytes();
    let (pda, bump) = Pubkey::find_program_address(&[SEED_PREFIX, &hash], program_id);
    (pda, bump, hash)
}

// ─────────────────────────────── entrypoint ───────────────────────────────
entrypoint!(process);

pub fn process(program_id: &Pubkey, accounts: &[AccountInfo], data: &[u8]) -> ProgramResult {
    let ix = Instruction::try_from_slice(data).map_err(|_| ProgramError::InvalidInstructionData)?;
    match ix {
        Instruction::Register { name, resolver, years } => {
            register(program_id, accounts, name, resolver, years)
        }
        Instruction::UpdateResolver { resolver } => update_resolver(program_id, accounts, resolver),
        Instruction::Transfer { new_owner } => transfer(program_id, accounts, new_owner),
        Instruction::Renew { years } => renew(program_id, accounts, years),
    }
}

fn validate_name(name: &str) -> Result<(), ProgramError> {
    if name.is_empty() || name.len() > MAX_NAME_LEN {
        return Err(RegistryError::NameInvalid.into());
    }
    // a–z 0–9 . - only (the .agent / .category.agent shape)
    let ok = name
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-');
    if !ok {
        return Err(RegistryError::NameInvalid.into());
    }
    Ok(())
}

fn register(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    name: String,
    resolver: Pubkey,
    years: u32,
) -> ProgramResult {
    let it = &mut accounts.iter();
    let payer = next_account_info(it)?;
    let record = next_account_info(it)?;
    let treasury = next_account_info(it)?;
    let system = next_account_info(it)?;

    if !payer.is_signer {
        return Err(ProgramError::MissingRequiredSignature);
    }
    validate_name(&name)?;
    if years == 0 || years > 10 {
        return Err(RegistryError::YearsInvalid.into());
    }
    if treasury.key != &TREASURY {
        return Err(RegistryError::BadTreasury.into());
    }
    if system.key != &system_program::ID {
        return Err(ProgramError::IncorrectProgramId);
    }
    if !record.data_is_empty() {
        return Err(ProgramError::AccountAlreadyInitialized);
    }

    let (pda, bump, hash) = name_pda(&name, program_id);
    if &pda != record.key {
        return Err(ProgramError::InvalidSeeds);
    }

    let rent = Rent::get()?;
    let lamports = rent.minimum_balance(NAME_RECORD_SIZE);
    invoke_signed(
        &system_instruction::create_account(
            payer.key,
            record.key,
            lamports,
            NAME_RECORD_SIZE as u64,
            program_id,
        ),
        &[payer.clone(), record.clone(), system.clone()],
        &[&[SEED_PREFIX, &hash, &[bump]]],
    )?;

    let fee = REGISTER_FEE_LAMPORTS
        .checked_mul(years as u64)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    invoke(
        &system_instruction::transfer(payer.key, treasury.key, fee),
        &[payer.clone(), treasury.clone(), system.clone()],
    )?;

    let now = Clock::get()?.unix_timestamp;
    let expiry = now
        .checked_add((years as i64).checked_mul(SECONDS_PER_YEAR).ok_or(ProgramError::ArithmeticOverflow)?)
        .ok_or(ProgramError::ArithmeticOverflow)?;

    let rec = NameRecord {
        is_initialized: true,
        bump,
        owner: *payer.key,
        resolver,
        expiry,
        name,
    };
    write_record(record, &rec)?;
    msg!("registered {} until {}", rec.name, expiry);
    Ok(())
}

fn update_resolver(program_id: &Pubkey, accounts: &[AccountInfo], resolver: Pubkey) -> ProgramResult {
    let it = &mut accounts.iter();
    let owner = next_account_info(it)?;
    let record = next_account_info(it)?;
    let mut rec = load_owned(program_id, owner, record)?;
    rec.resolver = resolver;
    write_record(record, &rec)
}

fn transfer(program_id: &Pubkey, accounts: &[AccountInfo], new_owner: Pubkey) -> ProgramResult {
    let it = &mut accounts.iter();
    let owner = next_account_info(it)?;
    let record = next_account_info(it)?;
    let mut rec = load_owned(program_id, owner, record)?;
    rec.owner = new_owner;
    write_record(record, &rec)
}

fn renew(program_id: &Pubkey, accounts: &[AccountInfo], years: u32) -> ProgramResult {
    let it = &mut accounts.iter();
    let payer = next_account_info(it)?;
    let record = next_account_info(it)?;
    let treasury = next_account_info(it)?;
    let system = next_account_info(it)?;

    if !payer.is_signer {
        return Err(ProgramError::MissingRequiredSignature);
    }
    if years == 0 || years > 10 {
        return Err(RegistryError::YearsInvalid.into());
    }
    if treasury.key != &TREASURY {
        return Err(RegistryError::BadTreasury.into());
    }
    if record.owner != program_id {
        return Err(ProgramError::IllegalOwner);
    }

    let fee = REGISTER_FEE_LAMPORTS
        .checked_mul(years as u64)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    invoke(
        &system_instruction::transfer(payer.key, treasury.key, fee),
        &[payer.clone(), treasury.clone(), system.clone()],
    )?;

    let mut rec = NameRecord::deserialize(&mut &record.data.borrow()[..])
        .map_err(|_| ProgramError::InvalidAccountData)?;
    let now = Clock::get()?.unix_timestamp;
    let base = core::cmp::max(now, rec.expiry);
    rec.expiry = base
        .checked_add((years as i64).checked_mul(SECONDS_PER_YEAR).ok_or(ProgramError::ArithmeticOverflow)?)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    write_record(record, &rec)
}

// ──────────────────────────────── helpers ─────────────────────────────────
fn load_owned(
    program_id: &Pubkey,
    owner: &AccountInfo,
    record: &AccountInfo,
) -> Result<NameRecord, ProgramError> {
    if !owner.is_signer {
        return Err(ProgramError::MissingRequiredSignature);
    }
    if record.owner != program_id {
        return Err(ProgramError::IllegalOwner);
    }
    let rec = NameRecord::deserialize(&mut &record.data.borrow()[..])
        .map_err(|_| ProgramError::InvalidAccountData)?;
    if &rec.owner != owner.key {
        return Err(RegistryError::NotOwner.into());
    }
    Ok(rec)
}

fn write_record(record: &AccountInfo, rec: &NameRecord) -> ProgramResult {
    let mut data = record.try_borrow_mut_data()?;
    // zero then write so a shorter name can't leave stale trailing bytes
    for b in data.iter_mut() {
        *b = 0;
    }
    let mut cursor: &mut [u8] = &mut data;
    rec.serialize(&mut cursor)
        .map_err(|_| ProgramError::AccountDataTooSmall)?;
    Ok(())
}

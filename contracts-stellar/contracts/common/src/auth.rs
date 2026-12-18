use soroban_sdk::{
    auth::{ContractContext, InvokerContractAuthEntry, SubContractInvocation},
    symbol_short, vec, Address, Env, IntoVal,
};

/// Pre-authorizes the CURRENT contract as `from` for exactly one
/// `token.transfer(from = current_contract, to, amount)` sub-invocation. Call it right before the
/// cross-contract call during which `token.transfer` runs. No approve pattern is used anywhere.
pub fn authorize_transfer(e: &Env, token: &Address, to: &Address, amount: i128) {
    e.authorize_as_current_contract(vec![
        e,
        InvokerContractAuthEntry::Contract(SubContractInvocation {
            context: ContractContext {
                contract: token.clone(),
                fn_name: symbol_short!("transfer"),
                args: vec![
                    e,
                    e.current_contract_address().into_val(e),
                    to.into_val(e),
                    amount.into_val(e),
                ],
            },
            sub_invocations: vec![e],
        }),
    ]);
}

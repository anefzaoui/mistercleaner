//! What only the test machines may run: changes an administrator makes (HKLM, owners given back,
//! the real `%ProgramData%`, restore points). Each test is `#[ignore]`d and named `vm_*`; the
//! test machines' script runs them elevated, one machine at a time, and reverts the machine
//! after (`tools/dev/engine-vm.ps1`).

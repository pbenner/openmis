//! T019 black-box recovery requirements. A real scenario runner must inject faults
//! into isolated fixture processes and observe PostgreSQL/POSIX participants. A
//! passing JSON document alone is not a harness implementation. T032 supplies
//! actual process-crash executors; unavailable fixtures fail explicitly.
mod coordinator;
mod fencing;
mod support;

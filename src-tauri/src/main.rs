fn main() {
    if sshpilot_lib::run_askpass_if_requested() {
        return;
    }
    sshpilot_lib::run();
}

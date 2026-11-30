// リリースのビルドで、Windows に余分なコンソールの窓を出さない
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    altair_lib::run()
}

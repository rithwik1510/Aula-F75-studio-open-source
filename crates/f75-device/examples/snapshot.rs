use f75_device::DeviceService;

fn main() {
    let mut service = DeviceService::new();
    println!("{:#?}", service.snapshot());
}

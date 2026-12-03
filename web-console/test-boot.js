import { createKernel, fetchDistro } from "unkernel";

console.log("Booting Alpine Linux via unkernel...");

try {
    const distro = await fetchDistro("alpine");
    console.log(`Distro ready: ${distro}`);
    
    const vm = await createKernel({ 
        distro,
        memoryMiB: 512,
    });
    
    let output = "";
    vm.onOutput((bytes) => {
        const text = new TextDecoder().decode(bytes);
        output += text;
        process.stdout.write(text);
    });
    
    // Wait for boot to complete
    await new Promise(r => setTimeout(r, 3000));
    
    // Test a command
    vm.write("uname -a\n");
    await new Promise(r => setTimeout(r, 2000));
    
    vm.write("echo 'chitin-web-console: unkernel integration OK'\n");
    await new Promise(r => setTimeout(r, 1000));
    
    console.log("\n--- Test complete ---");
    process.exit(0);
    
} catch (err) {
    console.error(`Boot failed: ${err.message}`);
    if (err.cause) console.error(`Cause: ${err.cause}`);
    process.exit(1);
}

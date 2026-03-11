
import pygame
pygame.init()
pygame.joystick.init()

for i in range(pygame.joystick.get_count()):
    joy = pygame.joystick.Joystick(i)
    joy.init()
    print(f"Joystick {i}: {joy.get_name()}")
    print(f"  Buttons: {joy.get_numbuttons()}")
    print(f"  Axes: {joy.get_numaxes()}")
    print(f"  Hats: {joy.get_numhats()}")

print("\nListening for events (press buttons, Ctrl+C to exit)...")
while True:
    for event in pygame.event.get():
        if event.type == pygame.JOYBUTTONDOWN:
            print(f"Button {event.button} DOWN")
        elif event.type == pygame.JOYBUTTONUP:
            print(f"Button {event.button} UP")
        elif event.type == pygame.JOYAXISMOTION:
            print(f"Axis {event.axis}: {event.value:.2f}")
        elif event.type == pygame.JOYHATMOTION:
            print(f"Hat {event.hat}: {event.value}")
